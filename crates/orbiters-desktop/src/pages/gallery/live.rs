//! The cards of 3D captures drawn live (batch 1233, row 16): the reconstruction itself, small, from where the picture's camera stood, turning
//! with the card's place on the screen as the list scrolls and with the pointer on it.
//!
//! Where a card's camera is, is one thing ([`Pose`]): the scroll, the pointer and the window its capture opens in only say where it goes, and it
//! goes there from where it is, no faster than [`FASTEST`]. The window takes the card's view over on its way out and gives it back on its way
//! in ([`Over`], `splats::inside`).
//!
//! What it may cost is fixed. A card has a small set of its own (`orbiters_reconstruct::small`: what its view shows, a few megabytes, made once
//! and kept on the disk), only cards on the screen have one drawn, at most [`MOST`] of them, and one is drawn only when its camera or its size
//! changed: nothing at all while nothing moves. The drawing is on a thread of its own, a few cards at a time, resting [`REST`] times as
//! long as each took, and how many cards are live follows what one takes ([`lively`]): none where one would hold the window's frame back. A card shows its flat picture until its own is drawn,
//! and whenever the time is short; the two fade into each other, the turn coming with the splats. Nothing of it runs while SteamVR does, nor on
//! an integrated GPU, a Mac's aside: the page lets go of it all.

use crate::gpu::Handles;
use crate::views;
use eframe::egui_wgpu::wgpu;
use egui::{pos2, Rect, TextureId};
use orbiters_core::locks::*;
use orbiters_core::reconstruction;
use orbiters_reconstruct::camera::{cross, normalize, Camera};
use orbiters_reconstruct::gaussians::{Gaussians, PACKED};
use orbiters_reconstruct::gpu::Gpu;
use orbiters_reconstruct::sky::SkyMap;
use orbiters_reconstruct::{edit, small};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::blur::Textures;
use orbiters_ui::viewer::smoothstep;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Cards live at once, at most.
const MOST: usize = 12;
/// The drawing thread rests this many times what a card took.
const REST: f32 = 0.15;
/// Every live card is drawn again within this while the list scrolls (seconds): what one takes decides how many are live.
const AGAIN: f32 = 0.2;
/// The longest the GPU may be held by one card (seconds): the window's own frame may wait behind it, and has 16.7 ms in all at 60 a second. (A
/// graphics card with nothing else to do stays at its lowest clock: there a card takes 6 to 13 ms, 2 to 4 once it is awake.)
const HELD: f32 = 0.014;
/// Cards are drawn together for as long as the GPU is held no longer than this (seconds): most of what one takes alone is waiting.
const TOGETHER: f32 = 0.007;
/// Drawings before how long one takes is known, and how long the cards stay flat once it was too long.
const KNOWN: usize = 8;
const PAUSE: Duration = Duration::from_secs(5);
/// How far a card's camera turns up and down between the bottom and the top of the page, each way, and with the pointer on it: across, up and
/// down (radians).
const SCROLLED: f32 = 0.19;
const POINTED: [f32; 2] = [0.15, 0.08];
/// The furthest it turns across and up or down, all in all: its small set is made for that.
const FURTHEST: [f32; 2] = [POINTED[0], SCROLLED + POINTED[1]];
/// How quickly it goes where it is told (the spring's rate, a second), and the fastest it turns (radians a second).
const RATE: f32 = 9.0;
const FASTEST: f32 = 1.5;
/// The longest a frame counts for (seconds): the window that draws again after a rest goes on from where it was.
const LONGEST: f32 = 1.0 / 30.0;
/// The nearest it may be to what it is told, there at last (radians), and the smallest turn worth a drawing: a quarter of a pixel.
const THERE: f32 = 0.0004;
const STEP: f32 = 0.0008;
/// What it turns about is no further than this (metres): about something far away a small turn would carry the camera through the floor.
const PIVOT: f32 = 4.0;
/// How much more of a turned picture may be empty than of the picture itself, and how much of it may have something come in front, much nearer
/// than what the picture is of: the camera turns no further that way than where either is reached.
const EMPTY: f32 = 0.015;
const CLOSE: f32 = 0.01;
/// A card gone from the screen keeps its splats this long (it scrolls back).
const KEPT: Duration = Duration::from_secs(3);
/// What a card's small set is made for: its height in pixels, and how much around its picture.
const MADE_H: u32 = 270;
const MARGIN: f32 = 16.0;
/// The most pixels a card is drawn at.
const PIXELS: f32 = 640.0 * 400.0;
/// The widest sky map a card has.
const SKY: usize = 512;
/// The folder of the small sets, the bytes it may hold, and their form.
const FOLDER: &str = "small-3d";
const DISK: u64 = 320 << 20;
const FORM: u32 = 2;

/// The walk (`--only live-cards`) compares with the page as it is without them.
pub(crate) static FLAT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Its film shows every card live, whatever else the computer does.
pub(crate) static ALL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether cards are drawn live on the window's GPU. Not on an integrated one: a card holds a UHD 770 for 12 ms, whatever its size, and the
/// page's frames took four times as long at the 95th of a hundred while it scrolled. A Mac's own GPU says it is integrated too and is taken
/// to be above that one: there the budget alone decides (not measured on one yet).
pub(super) fn allowed(gpu: &Handles) -> bool {
    (!gpu.adapter.integrated || cfg!(target_os = "macos")) && !FLAT.load(std::sync::atomic::Ordering::Relaxed)
}

/// What a card's splats are read from.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Source {
    /// A capture's folder on this computer, made here or fetched from another of the person's.
    Session(PathBuf),
    /// The file of one from Orbiters, where it starts and which way it looks, and its picture's shape.
    Fetched { file: PathBuf, eye: [f32; 3], forward: [f32; 3], shape: f32 },
}

/// A capture's small set, and the picture it is of.
struct Small {
    g: Gaussians,
    sky: Option<SkyMap>,
    eye: [f32; 3],
    forward: [f32; 3],
    up: [f32; 3],
    fov_y: f32,
    /// The picture's shape, width over height.
    shape: f32,
    /// How far ahead what it turns about is.
    depth: f32,
    /// How far it may turn: up, down, to the right, to the left (radians, none negative).
    reach: [f32; 4],
}

/// A camera at `eye` turned by `pose` (radians: to the right, up) about what stands `depth` ahead of it: where it is then, and what it looks to.
pub(in crate::pages) fn turned(eye: [f32; 3], forward: [f32; 3], up: [f32; 3], depth: f32, pose: [f32; 2]) -> ([f32; 3], [f32; 3]) {
    let f = normalize(forward);
    let side = normalize(cross(up, f));
    let up = cross(f, side);
    let ((sy, cy), (sp, cp)) = (pose[0].sin_cos(), pose[1].sin_cos());
    let ahead: [f32; 3] = std::array::from_fn(|k| (f[k] * cy - side[k] * sy) * cp - up[k] * sp);
    (std::array::from_fn(|k| eye[k] + (f[k] - ahead[k]) * depth), ahead)
}

impl Small {
    /// The camera turned by `pose` ([`turned`]), its picture drawn `size` large and shown in a frame of shape `frame`.
    fn camera(&self, pose: [f32; 2], (w, h): (u32, u32), frame: f32) -> Camera {
        let (eye, forward) = turned(self.eye, self.forward, self.up, self.depth, pose);
        let fov = crate::pages::splats::framing(self.fov_y, self.shape, frame, w as f32 / h as f32);
        Camera::look(eye, forward, self.up, fov, w, h)
    }

    fn make(of: &Source) -> anyhow::Result<Self> {
        match of {
            Source::Session(dir) => Self::of_session(dir),
            Source::Fetched { file, eye, forward, shape } => {
                let g = orbiters_reconstruct::web::read_splat(&std::fs::read(file)?)?;
                let v = views::View { position: *eye, forward: *forward, fov_y: crate::pages::splats::SHARED_FOV_Y, time_ns: None, framed: false };
                Self::seen_from(g, None, v, [0.0, 1.0, 0.0], *shape)
            }
        }
    }

    /// Of the reconstructed capture in `dir`, its edits applied.
    fn of_session(dir: &Path) -> anyhow::Result<Self> {
        let result = reconstruction::result_dir(dir);
        let (g, _, _) = edit::read_edited(&result.join(reconstruction::PLY_FILE))?;
        let sky = match orbiters_reconstruct::lights::sky_file(&result) {
            Some(file) => Some(smaller(SkyMap::read(&file)?)),
            None => None,
        };
        let p = views::pictured(dir).ok_or_else(|| anyhow::anyhow!("no picture of its own"))?; // i18n: not shown
        let (all, _) = views::recorded(dir)?;
        let v = all.get(p.index).copied().ok_or_else(|| anyhow::anyhow!("no such view"))?; // i18n: not shown
        Self::seen_from(g, sky, views::View { forward: p.forward, fov_y: p.fov_y, ..v }, p.up, shape_of(dir).unwrap_or(16.0 / 9.0))
    }

    /// What of `g` a picture of shape `shape` from `v` shows, turned as far as a card turns.
    fn seen_from(g: Gaussians, sky: Option<SkyMap>, v: views::View, up: [f32; 3], shape: f32) -> anyhow::Result<Self> {
        let depth = views::depth_ahead(&g, &v).min(PIVOT);
        let mut made = Self { g: Gaussians::default(), sky, eye: v.position, forward: v.forward, up, fov_y: v.fov_y, shape, depth, reach: [0.0; 4] };
        let w = ((MADE_H as f32 * shape) as u32).max(16);
        let look = |across: f32, up: f32| {
            let (eye, forward) = turned(made.eye, made.forward, made.up, made.depth, [across * FURTHEST[0], up * FURTHEST[1]]);
            Camera::look(eye, forward, made.up, made.fov_y, w, MADE_H)
        };
        // Its own place, then half and all of the way up, down, right and left, then the corners.
        let at = [(0.0, 0.0), (0.0, 0.5), (0.0, 1.0), (0.0, -0.5), (0.0, -1.0), (0.5, 0.0), (1.0, 0.0), (-0.5, 0.0), (-1.0, 0.0)];
        let corners = [(1.0, 0.5), (1.0, 1.0), (1.0, -0.5), (1.0, -1.0), (-1.0, 0.5), (-1.0, 1.0), (-1.0, -0.5), (-1.0, -1.0)];
        let cams: Vec<Camera> = at.iter().chain(&corners).map(|(x, y)| look(*x, *y)).collect();
        let (g, seen) = small::of_views(&g, &cams, MARGIN);
        anyhow::ensure!(!g.is_empty(), "nothing in its picture"); // i18n: not shown
        let over = |i: usize| past(&seen[0], &seen[i], made.depth, made.sky.is_some());
        let reach = [(1, 2, 1), (3, 4, 1), (5, 6, 0), (7, 8, 0)].map(|(half, whole, of)| FURTHEST[of] * reached(over(half), over(whole)));
        (made.g, made.reach) = (g, reach);
        Ok(made)
    }

    fn write(&self, path: &Path) -> std::io::Result<()> {
        let n = [self.eye, self.forward, self.up].concat().into_iter().chain([self.fov_y, self.shape, self.depth]).chain(self.reach).collect::<Vec<f32>>();
        let mut out = Vec::new();
        for v in [FORM, self.g.len() as u32, self.sky.as_ref().map_or(0, |s| s.width)] {
            out.extend(v.to_le_bytes());
        }
        out.extend(n.iter().chain(&self.g.pack()).flat_map(|v| v.to_le_bytes()));
        if let Some(s) = &self.sky {
            out.extend(s.rgb.iter().flatten().map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
        }
        let part = path.with_extension("part");
        std::fs::write(&part, out)?;
        std::fs::rename(&part, path)
    }

    fn read(path: &Path) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        let word = |i: usize| bytes.get(4 * i..4 * i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let (count, width) = (word(1)? as usize, word(2)? as usize);
        let body = 76 + count.checked_mul(PACKED * 4)?;
        let sky = width * (width / 2) * 3;
        if word(0)? != FORM || bytes.len() != body.checked_add(sky)? {
            return None;
        }
        let f: Vec<f32> = bytes[12..body].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        let three = |i: usize| [f[i], f[i + 1], f[i + 2]];
        let rgb = bytes[body..].as_chunks::<3>().0.iter().map(|c| c.map(|v| f32::from(v) / 255.0)).collect();
        Some(Self {
            g: Gaussians::unpack(&f[16..]),
            sky: (width > 0).then_some(SkyMap { width: width as u32, rgb }),
            eye: three(0),
            forward: three(3),
            up: three(6),
            fov_y: f[9],
            shape: f[10],
            depth: f[11],
            reach: [f[12], f[13], f[14], f[15]],
        })
    }
}

/// How bad a turned picture is beside the picture itself, 1 the most that is taken: how much more of it is empty (nothing is, under a sky), and
/// how much of it something came in front of, much nearer than what it turns about.
fn past(own: &small::Seen, turned: &small::Seen, depth: f32, sky: bool) -> f32 {
    let close = |s: &small::Seen| s.ahead.iter().flatten().filter(|z| **z < 0.35 * depth).count() as f32 / s.ahead.len().max(1) as f32;
    let empty = if sky { 0.0 } else { turned.open - own.open };
    (empty / EMPTY).max((close(turned) - close(own)) / CLOSE)
}

/// How much of a way is taken, whose half is as bad as `half` and its end as bad as `whole` ([`past`]).
fn reached(half: f32, whole: f32) -> f32 {
    if half > 1.0 {
        0.5 / half
    } else if whole > 1.0 {
        0.5 + 0.5 * (1.0 - half) / (whole - half)
    } else {
        1.0
    }
}

/// The shape of a session's own picture: its frames' without the capture's rows.
fn shape_of(dir: &Path) -> Option<f32> {
    let records = orbiters_core::bundle::read_records(dir).ok()?;
    let r = records.first()?;
    let rows = orbiters_core::bundle::capture_picture_rect(r.width.max(1), r.height.max(1));
    Some((rows.x1 - rows.x0) as f32 / (rows.y1 - rows.y0).max(1) as f32)
}

/// A sky map no wider than [`SKY`].
fn smaller(s: SkyMap) -> SkyMap {
    let w = s.width as usize;
    let by = w.div_ceil(SKY).next_power_of_two();
    if by == 1 || !w.is_multiple_of(4 * by) {
        return s;
    }
    let to = w / by;
    let rgb = (0..to * (to / 2))
        .map(|i| {
            let (x, y) = (i % to * by, i / to * by);
            let mut sum = [0.0f32; 3];
            for c in (0..by * by).map(|k| s.rgb[(y + k / by) * w + x + k % by]) {
                for (a, b) in sum.iter_mut().zip(c) {
                    *a += b / (by * by) as f32;
                }
            }
            sum
        })
        .collect();
    SkyMap { width: to as u32, rgb }
}

/// The file of a capture's small set, for its reconstruction and edits as they are now.
fn file_of(of: &Source, folder: &Path) -> Option<PathBuf> {
    use std::hash::{Hash as _, Hasher as _};
    let mut h = std::hash::DefaultHasher::new();
    match of {
        Source::Session(dir) => {
            let result = reconstruction::result_dir(dir);
            let m = std::fs::metadata(result.join(reconstruction::PLY_FILE)).ok()?;
            (dir, m.len(), m.modified().ok()?, edit::generation(&result).ok()?).hash(&mut h);
        }
        Source::Fetched { file, eye, forward, shape } => {
            let m = std::fs::metadata(file).ok()?;
            let from = [*eye, *forward].concat().into_iter().chain([*shape]).map(f32::to_bits).collect::<Vec<_>>();
            (file, m.len(), m.modified().ok()?, from).hash(&mut h);
        }
    }
    Some(folder.join(format!("{:016x}.bin", h.finish())))
}

/// The small set of a capture: the one on the disk, or made now and kept there, the ones used longest ago going.
fn small_of(of: &Source, folder: &Path) -> anyhow::Result<Small> {
    let path = file_of(of, folder);
    if let Some(s) = path.as_deref().and_then(Small::read) {
        if let Some(f) = path.as_deref().and_then(|p| std::fs::File::options().write(true).open(p).ok()) {
            let _ = f.set_modified(std::time::SystemTime::now());
        }
        return Ok(s);
    }
    let made = small::calmly(|| Small::make(of))?;
    if let Some(p) = path {
        // Without its file it is made again the next time: nothing else is lost.
        if std::fs::create_dir_all(folder).is_ok() && made.write(&p).is_ok() {
            trim(folder, DISK);
        }
    }
    Ok(made)
}

/// Removes the files used longest ago until `folder` holds no more than `most` bytes.
fn trim(folder: &Path, most: u64) {
    let Ok(read) = std::fs::read_dir(folder) else { return };
    let mut files: Vec<_> = read.flatten().filter_map(|e| e.metadata().ok().filter(|m| m.is_file()).and_then(|m| Some((m.modified().ok()?, m.len(), e.path())))).collect();
    files.sort();
    let mut held: u64 = files.iter().map(|f| f.1).sum();
    for (_, bytes, path) in files {
        if held <= most {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            held -= bytes;
        }
    }
}

/// Where a card's camera is: turned to the right and up (radians) from its picture's own place, and how fast it goes. It starts there, as the
/// flat picture does.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Pose {
    at: [f32; 2],
    speed: [f32; 2],
}

impl Pose {
    /// `dt` seconds nearer to `to`, on a spring that never goes past it, no faster than [`FASTEST`]; whether it still moves.
    fn step(&mut self, to: [f32; 2], dt: f32) -> bool {
        let dt = dt.clamp(0.0, LONGEST);
        let e = (-RATE * dt).exp();
        let mut by = [0.0f32; 2];
        for k in 0..2 {
            let off = self.at[k] - to[k];
            let n = self.speed[k] + RATE * off;
            by[k] = (off + n * dt) * e - off;
            self.speed[k] = (self.speed[k] - RATE * n * dt) * e;
        }
        let (went, speed) = (by[0].hypot(by[1]), self.speed[0].hypot(self.speed[1]));
        let held = (FASTEST * dt / went.max(1e-9)).min(1.0);
        let slowed = (FASTEST / speed.max(1e-9)).min(1.0);
        for k in 0..2 {
            self.at[k] += by[k] * held;
            self.speed[k] *= slowed;
        }
        if (self.at[0] - to[0]).hypot(self.at[1] - to[1]) < THERE && self.speed[0].hypot(self.speed[1]) < 10.0 * THERE {
            *self = Self { at: to, speed: [0.0; 2] };
            return false;
        }
        true
    }
}

/// Where a card's camera goes: with the card's place in the page (`off`: -1 at its top, 1 at its bottom) and the pointer's on the card (-1 to 1
/// across and down), as far as its capture bears (`reach`). From the bottom of the page to the top it turns by twice [`SCROLLED`] where it can: a
/// capture that bears little one way (a floor just under the camera) turns further the other way, its middle no longer the picture's own place.
fn told(off: f32, pointer: Option<[f32; 2]>, reach: [f32; 4]) -> [f32; 2] {
    let p = pointer.unwrap_or_default().map(|v| v.clamp(-1.0, 1.0));
    let across = p[0] * POINTED[0] / FURTHEST[0];
    let way = |own: f32, other: f32| own.min(2.0 * SCROLLED - other.min(SCROLLED));
    let (high, low) = (way(reach[0], reach[1]), way(reach[1], reach[0]));
    let up = 0.5 * (high - low) + 0.5 * off * (high + low) - p[1] * POINTED[1];
    [across * if across > 0.0 { reach[2] } else { reach[3] }, up.clamp(-reach[1], reach[0])]
}

/// A card as the page asks for it: which reconstruction, how large and in what shape, and where its camera is.
#[derive(Clone, Debug, PartialEq)]
struct Ask {
    key: String,
    of: Source,
    /// Its reconstruction and edits: another word is another set.
    stamp: String,
    size: (u32, u32),
    frame: f32,
    pose: [f32; 2],
    /// The pointer is on it: it is drawn before the others.
    pointed: bool,
}

/// How many cards may be live when one takes `each` seconds, `held` of them on the GPU: all of them are drawn again within [`AGAIN`], the
/// rests included.
fn lively(each: f32, held: f32) -> usize {
    if held > HELD {
        return 0;
    }
    ((AGAIN / (each.max(1e-5) * (1.0 + REST))) as usize).min(MOST)
}

/// A card's texture, once drawn.
#[derive(Clone)]
struct Drawn {
    serial: u64,
    view: wgpu::TextureView,
    size: (u32, u32),
    /// Of its small set.
    reach: [f32; 4],
    depth: f32,
}

#[derive(Default)]
struct State {
    /// The cards on the screen, those nearest its middle first.
    asks: Vec<Ask>,
    changed: bool,
    /// Sets on their way to the drawing thread; none for a capture that has none (not tried again).
    made: HashMap<(String, String), Option<Small>>,
    /// Of what the drawing thread holds.
    held: HashSet<(String, String)>,
    drawn: HashMap<String, Drawn>,
    /// Cards that may be live.
    live: usize,
    /// What one took last (the middle of the last ones, seconds), and how many were drawn.
    each: f32,
    /// How long of that the GPU was held.
    gpu: f32,
    count: u64,
    quit: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

/// The splats and the texture of one card.
struct Card {
    stamp: String,
    small: Small,
    gpu: Gpu,
    texture: Option<Drawn>,
    last: Option<Ask>,
    /// When it was last drawn, and last asked for.
    at: Option<Instant>,
    seen: Instant,
    checks: u8,
}

/// Reads or makes the sets of the cards asked for, one at a time.
fn load(shared: &Shared, folder: &Path, window: &(wgpu::Device, wgpu::Queue)) {
    crate::threads::lower_priority();
    loop {
        let next = {
            let mut s = shared.state.locked();
            loop {
                if s.quit {
                    return;
                }
                let live = s.live;
                let next = s.asks.iter().take(live).find(|a| {
                    let of = (a.key.clone(), a.stamp.clone());
                    !s.made.contains_key(&of) && !s.held.contains(&of)
                });
                if let Some(a) = next {
                    break a.clone();
                }
                s = shared.wake.wait_locked(s);
            }
        };
        let made = small_of(&next.of, folder);
        if let Err(e) = &made {
            orbiters_core::log_info!("a card of a 3D capture stays flat: {e}", e = format!("{e:#}"));
        }
        let mut s = shared.state.locked();
        s.made.insert((next.key, next.stamp), made.ok());
        s.changed = true;
        drop(s);
        shared.wake.notify_all();
        // Its still picture in the same lamps (they were kept, and the capture reconstructed again since): the two never differ for long.
        let Source::Session(dir) = &next.of else { continue };
        if edit::picture_behind(&reconstruction::result_dir(dir)) {
            let _working = crate::pages::Working::begin();
            if let Err(e) = crate::pages::splats::redraw_picture(dir, window.clone()) {
                orbiters_core::log_info!("the picture of a 3D capture stays as it is: {e}", e = format!("{e:#}"));
            }
        }
    }
}

/// Draws the cards asked for, one at a time and with rests, those drawn longest ago first.
fn draw(shared: &Shared, ctx: &egui::Context, device: &wgpu::Device, queue: &wgpu::Queue) {
    crate::threads::lower_priority();
    let mut cards: HashMap<String, Card> = HashMap::new();
    let mut took: VecDeque<(f32, f32)> = VecDeque::new();
    let mut short_since: Option<Instant> = None;
    loop {
        // What is asked, and the sets that came for it.
        let (asks, came) = {
            let mut s = shared.state.locked();
            loop {
                if s.quit {
                    return;
                }
                if s.changed {
                    break;
                }
                if cards.is_empty() && short_since.is_none() {
                    s = shared.wake.wait_locked(s);
                    continue;
                }
                let due = cards.values().any(|c| c.checks > 0);
                s = shared.wake.wait_timeout_locked(s, Duration::from_millis(if due { 16 } else { 500 })).0;
                if !s.quit {
                    break;
                }
            }
            s.changed = false;
            let live = s.live;
            let asks: Vec<Ask> = s.asks.iter().take(live).cloned().collect();
            let mut came = Vec::new();
            for a in &asks {
                // One at a time: each is megabytes sent to the GPU, between two frames of the window.
                if !came.is_empty() {
                    s.changed = true;
                    break;
                }
                let of = (a.key.clone(), a.stamp.clone());
                if s.made.get(&of).is_some_and(Option::is_some) {
                    if let Some(small) = s.made.remove(&of).flatten() {
                        came.push((a.clone(), small));
                    }
                    s.held.insert(of);
                }
            }
            (asks, came)
        };
        let now = Instant::now();
        for (a, small) in came {
            let mut gpu = renderer(device, queue);
            gpu.upload(&small.g);
            if let Some(map) = &small.sky {
                // (Without its sky the background shows there, as in a view of a capture that has none.)
                let _ = gpu.set_sky(Some((map.width, &map.rgb)));
            }
            let small = Small { g: Gaussians::default(), sky: None, ..small };
            cards.insert(a.key, Card { stamp: a.stamp, small, gpu, texture: None, last: None, at: None, seen: now, checks: 0 });
        }
        for a in &asks {
            if let Some(c) = cards.get_mut(&a.key) {
                c.seen = now;
            }
        }
        // Cards gone from the screen, or whose capture was made again.
        let gone: Vec<String> = cards.iter().filter(|(k, c)| now - c.seen > KEPT || asks.iter().any(|a| a.key == **k && a.stamp != c.stamp)).map(|(k, _)| k.clone()).collect();
        if !gone.is_empty() {
            let mut s = shared.state.locked();
            for k in gone {
                if let Some(c) = cards.remove(&k) {
                    s.held.remove(&(k.clone(), c.stamp));
                    s.drawn.remove(&k);
                }
            }
            s.changed = true;
            drop(s);
            shared.wake.notify_all();
        }
        // Too slow a while ago: tried again now and then.
        if short_since.is_some_and(|t| now - t > PAUSE) {
            short_since = None;
            took.clear();
            shared.state.locked().live = 1;
            shared.wake.notify_all();
        }
        // Those whose camera or size changed (or whose last frame left splats out): the one the pointer is on, then those drawn longest ago.
        let mut due: Vec<(bool, Option<Instant>, &Ask)> = Vec::new();
        for a in &asks {
            let Some(c) = cards.get_mut(&a.key) else { continue };
            let moved = c.last.as_ref().is_none_or(|l| l.size != a.size || l.frame != a.frame || (l.pose[0] - a.pose[0]).hypot(l.pose[1] - a.pose[1]) >= STEP);
            let again = !moved && c.checks > 0 && {
                c.checks -= 1;
                c.gpu.needs_redraw()
            };
            if moved || again {
                due.push((!a.pointed, c.at, a));
            }
        }
        if due.is_empty() {
            continue;
        }
        due.sort_by_key(|(rest, at, _)| (*rest, *at));
        // As many as the GPU is held briefly for, once that is known.
        let each = if took.is_empty() { TOGETHER } else { took.iter().map(|t| t.1).sum::<f32>() / took.len() as f32 };
        due.truncate(((TOGETHER / each.max(1e-5)) as usize).clamp(1, 4));
        let started = Instant::now();
        let mut fresh = false;
        let mut done: Vec<(&Ask, Drawn)> = Vec::new();
        for (_, _, a) in due {
            let Some(c) = cards.get_mut(&a.key) else { continue };
            let new = c.texture.as_ref().is_none_or(|t| t.size != a.size);
            fresh |= new;
            let t = match c.texture.take().filter(|_| !new) {
                Some(t) => t,
                None => texture(device, a.size, &c.small),
            };
            c.texture = Some(t.clone());
            c.checks = match c.gpu.draw(&c.small.camera(a.pose, a.size, a.frame), crate::pages::splats::BACKGROUND, &t.view, false) {
                Ok(()) => crate::pages::splats::REDRAW_CHECKS,
                Err(e) => {
                    orbiters_core::log_info!("a card of a 3D capture stays flat: {e}", e = format!("{e:#}"));
                    0
                }
            };
            done.push((a, t));
        }
        let submitted = Instant::now();
        let whole = finished(device, queue);
        let of = done.len().max(1) as f32;
        let held = submitted.elapsed().as_secs_f32() / of;
        let spent = started.elapsed().as_secs_f32();
        for (a, _) in &done {
            if let Some(c) = cards.get_mut(&a.key) {
                // (Not done within a second: drawn again.)
                c.last = whole.then(|| (*a).clone());
                c.at = Some(Instant::now());
            }
        }
        // A card's first frame makes its buffers and waits for its count: it says nothing of the next ones.
        if !fresh {
            took.push_back((spent / of, held));
            if took.len() > 15 {
                took.pop_front();
            }
        }
        let mut s = shared.state.locked();
        s.count += done.len() as u64;
        for (a, t) in done {
            if whole && s.drawn.get(&a.key).is_none_or(|d| d.serial != t.serial) {
                s.drawn.insert(a.key.clone(), t);
            }
        }
        if took.len() >= KNOWN {
            let middle = |of: fn(&(f32, f32)) -> f32| {
                let mut sorted: Vec<f32> = took.iter().map(of).collect();
                sorted.sort_by(f32::total_cmp);
                sorted[sorted.len() / 2]
            };
            (s.each, s.gpu) = (middle(|t| t.0), middle(|t| t.1));
            let most = if ALL.load(std::sync::atomic::Ordering::Relaxed) { MOST } else { lively(s.each, s.gpu) };
            // One more than there are is within what the measure wavers by.
            if most < s.live || most > s.live + 1 || most == MOST {
                s.live = most;
            }
            if s.live == 0 {
                short_since.get_or_insert(Instant::now());
            }
        }
        s.changed = true;
        drop(s);
        shared.wake.notify_all();
        anim::wake(ctx);
        std::thread::sleep(Duration::from_secs_f32((spent * REST).clamp(0.001, 0.25)));
    }
}

/// A renderer for a card. The kernels are made once for the window's device and shared by every card after: they take seconds to compile.
fn renderer(device: &wgpu::Device, queue: &wgpu::Queue) -> Gpu {
    static FIRST: Mutex<Option<(wgpu::Device, Gpu)>> = Mutex::new(None);
    let mut first = FIRST.locked();
    if first.as_ref().is_none_or(|(d, _)| d != device) {
        *first = Some((device.clone(), Gpu::renderer(device.clone(), queue.clone())));
    }
    first.as_ref().expect("just made").1.sibling()
}

/// Waits until the GPU is done with what was submitted, asking now and then: a wait inside the device would hold the window's own submissions
/// back. Whether it was within a second.
fn finished(device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    let done = Arc::new(AtomicBool::new(false));
    let d = done.clone();
    queue.on_submitted_work_done(move || d.store(true, Ordering::Release));
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(1) {
        let _ = device.poll(wgpu::PollType::Poll);
        if done.load(Ordering::Acquire) {
            return true;
        }
        std::thread::sleep(Duration::from_micros(300));
    }
    false
}

fn texture(device: &wgpu::Device, size: (u32, u32), of: &Small) -> Drawn {
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("a card's splats"), // i18n: not shown
        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    Drawn { serial: crate::pages::splats::next_target(), view: t.create_view(&Default::default()), size, reach: of.reach, depth: of.depth }
}

/// A card's texture as the window's painter knows it; it goes with it.
struct Shown {
    id: TextureId,
    textures: Textures,
    serial: u64,
    shape: f32,
    seen: Instant,
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.textures.write().free_texture(&self.id);
    }
}

/// The size a card is drawn at, and the one it has since when: a window on its way to another size draws no card again.
struct Sized {
    drawn: (u32, u32),
    now: (u32, u32),
    since: Instant,
}

/// What a card paints over its flat picture: the texture, its shape, how much of it shows, and where its camera is ([`turned`], about what stands
/// `depth` ahead).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::pages) struct Over {
    pub id: TextureId,
    pub shape: f32,
    pub alpha: f32,
    pub pose: [f32; 2],
    pub depth: f32,
}

impl Over {
    /// How much of it shows over the picture in its capture's window, `t` of the way open: all of it on the card, then the picture's own, which it
    /// has come to by then, or once it has.
    pub fn in_window(&self, t: f32) -> f32 {
        let turned = smoothstep(0.002, 0.016, self.pose[0].hypot(self.pose[1]));
        self.alpha * turned.max(1.0 - smoothstep(0.0, 0.7, t))
    }
}

/// How the page has a card, beside where it is.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Held {
    /// Where the pointer is on it (-1 to 1 across and down).
    pub pointer: Option<[f32; 2]>,
    /// Its window is open: its camera goes to the picture's own place.
    pub open: bool,
    /// The person wants less motion: it stays there.
    pub still: bool,
}

/// `pointer` on `picture`, from -1 to 1 across and down.
pub(super) fn on(picture: Rect, pointer: egui::Pos2) -> [f32; 2] {
    let v = (pointer - picture.center()) / (0.5 * picture.size()).max(egui::Vec2::splat(1.0));
    [v.x, v.y]
}

/// How the live cards go: drawn, of those asked for that can be, what one takes and how long of that the GPU is held (seconds), drawings so far.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Going {
    pub drawn: usize,
    pub of: usize,
    pub each: f32,
    pub gpu: f32,
    pub count: u64,
}

/// The page's live cards.
pub(super) struct Live {
    shared: Arc<Shared>,
    shown: HashMap<String, Shown>,
    sizes: HashMap<String, Sized>,
    /// Where each card's camera is, and this frame's time and length (seconds).
    poses: HashMap<String, (Pose, f64, Rect)>,
    time: f64,
    dt: f32,
    /// This frame's cards with how far each is from the middle, and last frame's.
    asks: Vec<(f32, Ask)>,
    asked: Vec<Ask>,
    page: Rect,
    /// Tells its cards' fades from those of the page's last visit.
    visit: u64,
}

impl Live {
    pub(super) fn start(ctx: &egui::Context, gpu: &Handles) -> Self {
        let shared = Arc::new(Shared::default());
        shared.state.locked().live = MOST;
        let folder = crate::pages::cache_root().join(FOLDER);
        let (s, window) = (shared.clone(), (gpu.device.clone(), gpu.queue.clone()));
        let loads = std::thread::Builder::new().name("live cards' splats".into()).spawn(move || load(&s, &folder, &window)); // i18n: not shown
        let (s, c, device, queue) = (shared.clone(), ctx.clone(), gpu.device.clone(), gpu.queue.clone());
        let draws = std::thread::Builder::new().name("live cards".into()).spawn(move || draw(&s, &c, &device, &queue)); // i18n: not shown
        if loads.is_err() || draws.is_err() {
            shared.state.locked().quit = true;
            shared.wake.notify_all();
        }
        Self { shared, shown: HashMap::new(), sizes: HashMap::new(), poses: HashMap::new(), time: 0.0, dt: 0.0, asks: Vec::new(), asked: Vec::new(), page: Rect::NOTHING, visit: crate::pages::splats::next_target() }
    }

    /// A frame of the page starts, its list seen in `page`.
    pub(super) fn begin(&mut self, ctx: &egui::Context, page: Rect) {
        self.page = page;
        let time = ctx.input(|i| i.time);
        self.dt = (time - self.time) as f32;
        self.time = time;
        self.asks.clear();
    }

    /// The card `key` of the reconstructed capture `of` (`stamp`: which reconstruction and edits), its picture in `picture`: asks for it and
    /// gives what to paint over its flat picture.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn card(&mut self, ctx: &egui::Context, gpu: &Handles, key: &str, of: Source, stamp: String, picture: Rect, has: Held) -> Option<Over> {
        let now = Instant::now();
        let half = (0.5 * self.page.height()).max(1.0);
        let off = ((picture.center().y - self.page.center().y) / half).clamp(-1.0, 1.0);
        let drawn = {
            let s = self.shared.state.locked();
            let live = self.asked.iter().take(s.live).any(|a| a.key == key && a.stamp == stamp);
            s.drawn.get(key).cloned().filter(|_| live)
        };
        if let Some(d) = &drawn {
            let shape = d.size.0 as f32 / d.size.1 as f32;
            match self.shown.get_mut(key) {
                Some(n) => {
                    if n.serial != d.serial {
                        n.textures.write().update_egui_texture_from_wgpu_texture(&gpu.device, &d.view, wgpu::FilterMode::Linear, n.id);
                        (n.serial, n.shape) = (d.serial, shape);
                    }
                }
                None => {
                    let id = gpu.textures.write().register_native_texture(&gpu.device, &d.view, wgpu::FilterMode::Linear);
                    self.shown.insert(key.to_owned(), Shown { id, textures: gpu.textures.clone(), serial: d.serial, shape, seen: now });
                }
            }
        }
        let alpha = anim::toggle(ctx, egui::Id::unique(("live-card", self.visit, key)), drawn.is_some(), Spring::SOFT).clamp(0.0, 1.0);
        // The size it is drawn at stays while the card's own is changing.
        let px = picture.size() * ctx.pixels_per_point();
        let k = (PIXELS / px.x.max(1.0) / px.y.max(1.0)).sqrt().min(1.0);
        let size = (((px.x * k).round() as u32).max(16), ((px.y * k).round() as u32).max(16));
        let sized = self.sizes.entry(key.to_owned()).or_insert(Sized { drawn: size, now: size, since: now });
        if sized.now != size {
            (sized.now, sized.since) = (size, now);
        }
        if sized.drawn != size {
            if now - sized.since > Duration::from_millis(150) {
                sized.drawn = size;
            } else {
                ctx.request_repaint_after(Duration::from_millis(160));
            }
        }
        // It turns as it fades in: it starts as the flat picture is. (A frame later at the latest what it is told is there: its drawing.)
        let to = match &drawn {
            Some(d) if !has.open && !has.still => told(off, has.pointer, d.reach).map(|v| v * alpha),
            _ => [0.0; 2],
        };
        let (pose, seen, place) = self.poses.entry(key.to_owned()).or_insert((Pose::default(), self.time, picture));
        (*seen, *place) = (self.time, picture);
        if pose.step(to, self.dt) {
            ctx.request_repaint();
        }
        let pose = pose.at;
        let frame = picture.width() / picture.height().max(1.0);
        let ask = Ask { key: key.to_owned(), of, stamp, size: sized.drawn, frame, pose, pointed: has.pointer.is_some() };
        self.asks.push((off.abs(), ask));
        let n = self.shown.get_mut(key)?;
        n.seen = now;
        (alpha > 0.004).then_some(Over { id: n.id, shape: n.shape, alpha, pose, depth: drawn.as_ref().map_or(PIVOT, |d| d.depth) })
    }

    /// The frame's cards are all asked for.
    pub(super) fn end(&mut self) {
        self.asks.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.asks.truncate(MOST);
        if self.asks.iter().map(|a| &a.1).ne(self.asked.iter()) {
            self.asked = self.asks.iter().map(|a| a.1.clone()).collect();
            let mut s = self.shared.state.locked();
            s.asks.clone_from(&self.asked);
            s.changed = true;
            drop(s);
            self.shared.wake.notify_all();
        }
        let now = Instant::now();
        self.shown.retain(|_, n| now - n.seen < KEPT);
        let shown = &self.shown;
        self.sizes.retain(|k, s| shown.contains_key(k) || now - s.since < KEPT);
        // A card gone from the screen comes back as its picture is: it is flat then, until it is drawn again.
        let time = self.time;
        self.poses.retain(|_, (_, seen, _)| *seen == time);
    }

    /// Where each card is, where its camera is turned to and how far it may (screenshots).
    pub(super) fn poses(&self) -> Vec<(String, Rect, [f32; 2], [f32; 4])> {
        let s = self.shared.state.locked();
        self.poses.iter().map(|(k, (p, _, r))| (k.clone(), *r, p.at, s.drawn.get(k).map_or([0.0; 4], |d| d.reach))).collect()
    }

    /// How it goes (screenshots, the bench).
    pub(super) fn state(&self) -> Going {
        let s = self.shared.state.locked();
        let possible = self.asked.iter().take(s.live).filter(|a| !s.made.get(&(a.key.clone(), a.stamp.clone())).is_some_and(Option::is_none));
        let (mut drawn, mut of) = (0, 0);
        for a in possible {
            of += 1;
            drawn += usize::from(s.drawn.contains_key(&a.key));
        }
        Going { drawn, of, each: s.each, gpu: s.gpu, count: s.count }
    }
}

impl Drop for Live {
    /// The threads end after what they are at (not waited for).
    fn drop(&mut self) {
        self.shared.state.locked().quit = true;
        self.shared.wake.notify_all();
    }
}

/// The part of a card's texture of shape `shape` that covers `picture`, a little nearer with `zoom` as the flat picture is.
pub(in crate::pages) fn cover(picture: Rect, shape: f32, zoom: f32) -> Rect {
    let uv = crate::pages::sessions::cover_uv(picture, shape, zoom);
    // A pixel or less of difference is rounding.
    let near = |v: f32| if (v * zoom - 1.0).abs() < 0.006 { 1.0 / zoom } else { v };
    Rect::from_center_size(pos2(0.5, 0.5), egui::vec2(near(uv.width()), near(uv.height())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small() -> Small {
        let mut g = Gaussians::default();
        for i in 0..5 {
            g.push([i as f32, 0.5, 3.0], [-2.0; 3], [1.0, 0.0, 0.0, 0.0], 1.0, [0.2, 0.4, 0.6]);
        }
        let sky = SkyMap { width: 8, rgb: vec![[0.0, 0.2, 1.0]; 32] };
        Small { g, sky: Some(sky), eye: [1.0, 1.6, 0.0], forward: [0.0, 0.0, 1.0], up: [0.0, 1.0, 0.0], fov_y: 1.0, shape: 16.0 / 9.0, depth: 3.0, reach: [0.27, 0.1, 0.15, 0.05] }
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orbiters-live-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The file gives the set back; one cut short, or of another form, is none.
    #[test]
    fn a_small_set_comes_back_from_its_file() {
        let dir = folder("file");
        let path = dir.join("a.bin");
        let s = small();
        s.write(&path).unwrap();
        let back = Small::read(&path).unwrap();
        assert_eq!((back.g.pack(), back.eye, back.depth, back.shape, back.reach), (s.g.pack(), s.eye, s.depth, s.shape, s.reach));
        assert_eq!(back.sky.unwrap().rgb, s.sky.unwrap().rgb);
        let bytes = std::fs::read(&path).unwrap();
        std::fs::write(&path, &bytes[..bytes.len() - 1]).unwrap();
        assert!(Small::read(&path).is_none());
        std::fs::write(&path, [&9u32.to_le_bytes(), &bytes[4..]].concat()).unwrap();
        assert!(Small::read(&path).is_none());
        std::fs::remove_dir_all(dir).ok();
    }

    /// The folder keeps to its bytes, and the ones used last stay.
    #[test]
    fn the_folder_keeps_the_sets_used_last() {
        let dir = folder("trim");
        for (i, name) in ["a", "b", "c"].iter().enumerate() {
            let p = dir.join(name);
            std::fs::write(&p, [0u8; 100]).unwrap();
            let at = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1000 + i as u64);
            std::fs::File::options().write(true).open(p).unwrap().set_modified(at).unwrap();
        }
        trim(&dir, 200);
        assert!(!dir.join("a").exists() && dir.join("b").exists() && dir.join("c").exists());
        std::fs::remove_dir_all(dir).ok();
    }

    /// The camera turns about what the picture is of: that stays in its middle; a card low on the page is seen from above, and with the pointer on
    /// its right from the right.
    #[test]
    fn a_card_turns_about_what_it_shows() {
        let s = small();
        let subject = [1.0, 1.6, 3.0];
        let right = Camera::look(s.eye, s.forward, s.up, 1.0, 320, 180).r[0];
        for pose in [[0.0, 0.2], [0.0, -0.2], [0.15, 0.0], [-0.15, 0.1], [0.0, 0.0]] {
            let cam = s.camera(pose, (320, 180), 16.0 / 9.0);
            let v: [f32; 3] = std::array::from_fn(|k| (0..3).map(|j| cam.r[k][j] * subject[j]).sum::<f32>() + cam.t[k]);
            assert!(v[0].abs() < 1e-3 && v[1].abs() < 1e-3 && (v[2] - 3.0).abs() < 1e-3, "{v:?}");
            let moved: [f32; 3] = std::array::from_fn(|k| cam.position()[k] - s.eye[k]);
            assert!((moved[1] - 3.0 * pose[1].sin()).abs() < 1e-3, "{pose:?}: {moved:?}");
            assert!((0..3).map(|k| moved[k] * right[k]).sum::<f32>() * pose[0] >= -1e-6, "{pose:?}: {moved:?}");
        }
    }

    /// Whatever happens to a card, in whatever order and at whatever pace of frames (it scrolls, slowly or by a page, the pointer comes, moves,
    /// leaves, its window opens and closes, the page rests), its camera never turns by more than 3 degrees from a frame to the next, never past
    /// what it is told nor past what its capture bears, and comes to rest.
    #[test]
    fn a_card_never_jumps() {
        let mut seed = 9u32;
        let mut random = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        let reach = [FURTHEST[1], 0.12, FURTHEST[0], 0.05];
        let (mut pose, mut off, mut pointer, mut open, mut largest) = (Pose::default(), 1.0f32, None, false, 0.0f32);
        for _ in 0..200_000 {
            match (random() * 40.0) as u32 {
                0 => off = 2.0 * random() - 1.0,
                1..=8 => off = (off + 0.2 * random() - 0.1).clamp(-1.0, 1.0),
                9..=12 => pointer = Some([2.0 * random() - 1.0, 2.0 * random() - 1.0]),
                13 => pointer = None,
                14 => open = !open,
                _ => {}
            }
            let dt = if random() < 0.02 { 5.0 * random() } else { 0.002 + 0.03 * random() };
            let to = if open { [0.0; 2] } else { told(off, pointer, reach) };
            let before = pose.at;
            pose.step(to, dt);
            largest = largest.max((pose.at[0] - before[0]).hypot(pose.at[1] - before[1]));
            assert!(pose.at[1] < reach[0] + 1e-3 && pose.at[1] > -reach[1] - 1e-3 && pose.at[0] < reach[2] + 1e-3 && pose.at[0] > -reach[3] - 1e-3, "{pose:?}");
        }
        assert!(largest.to_degrees() < 3.0, "{}", largest.to_degrees());
        let frames = (0..600).take_while(|_| pose.step([0.1, 0.0], 1.0 / 60.0)).count();
        assert!(frames < 120 && pose == Pose { at: [0.1, 0.0], speed: [0.0; 2] }, "at rest, and nothing is drawn: {frames} {pose:?}");
    }

    /// The camera goes no further than where its capture starts to show holes, or something comes in front.
    #[test]
    fn a_card_turns_no_further_than_its_capture_bears() {
        assert_eq!((reached(0.2, 0.9), reached(2.0, 5.0), reached(0.5, 1.5)), (1.0, 0.25, 0.75));
        let seen = |open: f32, close: usize| small::Seen { open, ahead: (0..100).map(|i| Some(if i < close { 0.5 } else { 3.0 })).collect() };
        let own = seen(0.02, 0);
        assert!(past(&own, &seen(0.03, 0), 3.0, false) < 1.0 && past(&own, &seen(0.05, 0), 3.0, false) > 1.0);
        assert!(past(&own, &seen(0.5, 0), 3.0, true) < 1.0, "the sky is behind");
        assert!(past(&own, &seen(0.02, 10), 3.0, true) > 1.0);
        assert_eq!(told(1.0, Some([1.0, -1.0]), [0.2, 0.1, 0.05, 0.3]), [0.05, 0.2]);
        // All of the way between two that are equal, about the picture's own place; what one side lacks is on the other.
        let up = |off: f32, reach: [f32; 4]| told(off, None, reach)[1];
        assert!(up(0.0, [FURTHEST[1], FURTHEST[1], 0.1, 0.1]).abs() < 1e-6 && (up(1.0, [FURTHEST[1], FURTHEST[1], 0.1, 0.1]) - SCROLLED).abs() < 1e-6);
        let one = [FURTHEST[1], 0.01, 0.1, 0.1];
        assert!((up(1.0, one) - FURTHEST[1]).abs() < 1e-6 && (up(-1.0, one) + 0.01).abs() < 1e-6 && (up(0.0, one) - 0.13).abs() < 1e-6);
        assert_eq!(told(-1.0, None, [0.2, 0.0, 0.05, 0.3]), [0.0, 0.0]);
    }

    /// The slower a card, the fewer are live, down to none.
    #[test]
    fn as_many_cards_are_live_as_there_is_time_for() {
        assert_eq!(lively(0.002, 0.001), MOST);
        assert_eq!(lively(0.02, 0.002), 8);
        assert_eq!(lively(0.2, 0.002), 0);
        assert_eq!(lively(0.016, 0.015), 0, "the window's frame would wait for it");
    }

    #[test]
    fn a_sky_map_is_made_smaller_whole() {
        let s = smaller(SkyMap { width: 2048, rgb: vec![[0.25, 0.5, 0.75]; 2048 * 1024] });
        assert_eq!((s.width, s.rgb.len()), (512, 512 * 256));
        assert!(s.rgb.iter().all(|c| (c[0] - 0.25).abs() < 1e-3));
    }
}
