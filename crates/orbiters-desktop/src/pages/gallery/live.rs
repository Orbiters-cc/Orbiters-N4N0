//! The cards of 3D captures drawn live (batch 1233, row 16): the reconstruction itself, small, from where the picture's camera stood, leaning a
//! little with the card's place on the screen as the list scrolls.
//!
//! What it may cost is fixed. A card has a small set of its own (`orbiters_reconstruct::small`: what its view shows, a few megabytes, made once
//! and kept on the disk), only cards on the screen have one drawn, at most [`MOST`] of them, and one is drawn only when its place or its size
//! changed: nothing at all while the list stands still. The drawing is on a thread of its own, one card at a time, resting [`REST`] times as
//! long as each took, and how many cards are live follows what one takes ([`lively`]): none where one would hold the window's frame back. A card shows its flat picture until its own is drawn,
//! and whenever the time is short; the two fade into each other, the lean coming with the splats. Nothing of it runs while SteamVR does, nor on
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
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Cards live at once, at most.
const MOST: usize = 12;
/// The drawing thread rests this many times what a card took.
const REST: f32 = 0.4;
/// Every live card is drawn again within this while the list scrolls (seconds): what one takes decides how many are live.
const AGAIN: f32 = 0.2;
/// The longest the GPU may be held by one card (seconds): the window's own frame may wait behind it, and has 16.7 ms in all at 60 a second. (A
/// graphics card with nothing else to do stays at its lowest clock: there a card takes 6 to 13 ms, 2 to 4 once it is awake.)
const HELD: f32 = 0.014;
/// Drawings before how long one takes is known, and how long the cards stay flat once it was too long.
const KNOWN: usize = 8;
const PAUSE: Duration = Duration::from_secs(5);
/// How far a card leans at the top and the bottom of the page (radians).
const LEAN: f32 = 0.044;
/// The smallest change of a lean worth a drawing: a quarter of a pixel.
const STEP: f32 = 0.0008;
/// A card gone from the screen keeps its splats this long (it scrolls back).
const KEPT: Duration = Duration::from_secs(3);
/// What a card's small set is made for: its height in pixels, and how much around its picture.
const MADE_H: u32 = 270;
const MARGIN: f32 = 24.0;
/// The most pixels a card is drawn at.
const PIXELS: f32 = 640.0 * 400.0;
/// The widest sky map a card has.
const SKY: usize = 512;
/// The folder of the small sets, the bytes it may hold, and their form.
const FOLDER: &str = "small-3d";
const DISK: u64 = 160 << 20;
const FORM: u32 = 1;

/// The walk (`--only live-cards`) compares with the page as it is without them.
pub(crate) static FLAT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether cards are drawn live on the window's GPU. Not on an integrated one: a card holds a UHD 770 for 12 ms, whatever its size, and the
/// page's frames took four times as long at the 95th of a hundred while it scrolled. A Mac's own GPU says it is integrated too and is taken
/// to be above that one: there the budget alone decides (not measured on one yet).
pub(super) fn allowed(gpu: &Handles) -> bool {
    (!gpu.adapter.integrated || cfg!(target_os = "macos")) && !FLAT.load(std::sync::atomic::Ordering::Relaxed)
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
    /// How far ahead what it leans around is.
    depth: f32,
}

impl Small {
    /// The camera at `lean` (radians, up over the picture's own place), its picture drawn `size` large and shown in a frame of shape `frame`.
    fn camera(&self, lean: f32, (w, h): (u32, u32), frame: f32) -> Camera {
        let f = self.forward;
        let up = normalize(cross(f, normalize(cross(self.up, f))));
        let (s, c) = lean.sin_cos();
        let forward: [f32; 3] = std::array::from_fn(|k| f[k] * c - up[k] * s);
        let eye = std::array::from_fn(|k| self.eye[k] + (f[k] - forward[k]) * self.depth);
        let fov = crate::pages::splats::framing(self.fov_y, self.shape, frame, w as f32 / h as f32);
        Camera::look(eye, forward, up, fov, w, h)
    }

    /// Of the reconstructed capture in `dir`, its edits applied.
    fn make(dir: &Path) -> anyhow::Result<Self> {
        let result = reconstruction::result_dir(dir);
        let (g, _, _) = edit::read_edited(&result.join(reconstruction::PLY_FILE))?;
        let sky_file = result.join(reconstruction::SKY_FILE);
        let sky = if sky_file.is_file() { Some(smaller(SkyMap::read(&sky_file)?)) } else { None };
        let p = views::pictured(dir).ok_or_else(|| anyhow::anyhow!("no picture of its own"))?; // i18n: not shown
        let (all, _) = views::recorded(dir)?;
        let v = all.get(p.index).copied().ok_or_else(|| anyhow::anyhow!("no such view"))?; // i18n: not shown
        let depth = views::depth_ahead(&g, &views::View { forward: p.forward, fov_y: p.fov_y, ..v });
        let shape = shape_of(dir).unwrap_or(16.0 / 9.0);
        let mut made = Self { g: Gaussians::default(), sky, eye: v.position, forward: p.forward, up: p.up, fov_y: p.fov_y, shape, depth };
        let w = ((MADE_H as f32 * shape) as u32).max(16);
        let cam = Camera::look(made.eye, made.forward, made.up, made.fov_y, w, MADE_H);
        made.g = small::of_view(&g, &cam, MARGIN);
        anyhow::ensure!(!made.g.is_empty(), "nothing in its picture"); // i18n: not shown
        Ok(made)
    }

    fn write(&self, path: &Path) -> std::io::Result<()> {
        let n = [self.eye, self.forward, self.up].concat().into_iter().chain([self.fov_y, self.shape, self.depth]).collect::<Vec<f32>>();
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
        let body = 60 + count.checked_mul(PACKED * 4)?;
        let sky = width * (width / 2) * 3;
        if word(0)? != FORM || bytes.len() != body.checked_add(sky)? {
            return None;
        }
        let f: Vec<f32> = bytes[12..body].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        let three = |i: usize| [f[i], f[i + 1], f[i + 2]];
        let rgb = bytes[body..].as_chunks::<3>().0.iter().map(|c| c.map(|v| f32::from(v) / 255.0)).collect();
        Some(Self {
            g: Gaussians::unpack(&f[12..]),
            sky: (width > 0).then_some(SkyMap { width: width as u32, rgb }),
            eye: three(0),
            forward: three(3),
            up: three(6),
            fov_y: f[9],
            shape: f[10],
            depth: f[11],
        })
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

/// The file of `dir`'s small set, for its reconstruction and edits as they are now.
fn file_of(dir: &Path, folder: &Path) -> Option<PathBuf> {
    use std::hash::{Hash as _, Hasher as _};
    let result = reconstruction::result_dir(dir);
    let m = std::fs::metadata(result.join(reconstruction::PLY_FILE)).ok()?;
    let mut h = std::hash::DefaultHasher::new();
    (dir, m.len(), m.modified().ok()?, edit::generation(&result).ok()?).hash(&mut h);
    Some(folder.join(format!("{:016x}.bin", h.finish())))
}

/// The small set of `dir`: the one on the disk, or made now and kept there, the ones used longest ago going.
fn small_of(dir: &Path, folder: &Path) -> anyhow::Result<Small> {
    let path = file_of(dir, folder);
    if let Some(s) = path.as_deref().and_then(Small::read) {
        if let Some(f) = path.as_deref().and_then(|p| std::fs::File::options().write(true).open(p).ok()) {
            let _ = f.set_modified(std::time::SystemTime::now());
        }
        return Ok(s);
    }
    let made = small::calmly(|| Small::make(dir))?;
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

/// A card as the page asks for it: which reconstruction, how large and in what shape, and its lean.
#[derive(Clone, Debug, PartialEq)]
struct Ask {
    key: String,
    dir: PathBuf,
    /// Its reconstruction and edits: another word is another set.
    stamp: String,
    size: (u32, u32),
    frame: f32,
    lean: f32,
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
fn load(shared: &Shared, folder: &Path) {
    crate::overlay::translate::lower_priority();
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
        let made = small_of(&next.dir, folder);
        if let Err(e) = &made {
            orbiters_core::log_info!("a card of a 3D capture stays flat: {e}", e = format!("{e:#}"));
        }
        let mut s = shared.state.locked();
        s.made.insert((next.key, next.stamp), made.ok());
        s.changed = true;
        drop(s);
        shared.wake.notify_all();
    }
}

/// Draws the cards asked for, one at a time and with rests, those drawn longest ago first.
fn draw(shared: &Shared, ctx: &egui::Context, device: &wgpu::Device, queue: &wgpu::Queue) {
    crate::overlay::translate::lower_priority();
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
        // The one drawn longest ago whose place or size changed (or whose last frame left splats out).
        let mut due: Option<(Option<Instant>, &Ask)> = None;
        for a in &asks {
            let Some(c) = cards.get_mut(&a.key) else { continue };
            let moved = c.last.as_ref().is_none_or(|l| l.size != a.size || l.frame != a.frame || (l.lean - a.lean).abs() >= STEP);
            let again = !moved && c.checks > 0 && {
                c.checks -= 1;
                c.gpu.needs_redraw()
            };
            if (moved || again) && due.is_none_or(|(at, _)| c.at < at) {
                due = Some((c.at, a));
            }
        }
        let Some((_, a)) = due else { continue };
        let Some(c) = cards.get_mut(&a.key) else { continue };
        let fresh = c.texture.as_ref().is_none_or(|t| t.size != a.size);
        let t = match c.texture.take().filter(|_| !fresh) {
            Some(t) => t,
            None => texture(device, a.size),
        };
        c.texture = Some(t.clone());
        let started = Instant::now();
        c.checks = match c.gpu.draw(&c.small.camera(a.lean, a.size, a.frame), crate::pages::splats::BACKGROUND, &t.view, false) {
            Ok(()) => crate::pages::splats::REDRAW_CHECKS,
            Err(e) => {
                orbiters_core::log_info!("a card of a 3D capture stays flat: {e}", e = format!("{e:#}"));
                0
            }
        };
        let submitted = Instant::now();
        let whole = finished(device, queue);
        let held = submitted.elapsed().as_secs_f32();
        // (Not done within a second: drawn again.)
        c.last = whole.then(|| a.clone());
        c.at = Some(Instant::now());
        let spent = started.elapsed().as_secs_f32();
        // A card's first frame makes its buffers and waits for its count: it says nothing of the next ones.
        if !fresh {
            took.push_back((spent, held));
            if took.len() > 15 {
                took.pop_front();
            }
        }
        let mut s = shared.state.locked();
        s.count += 1;
        if whole && s.drawn.get(&a.key).is_none_or(|d| d.serial != t.serial) {
            s.drawn.insert(a.key.clone(), t);
        }
        if took.len() >= KNOWN {
            let middle = |of: fn(&(f32, f32)) -> f32| {
                let mut sorted: Vec<f32> = took.iter().map(of).collect();
                sorted.sort_by(f32::total_cmp);
                sorted[sorted.len() / 2]
            };
            (s.each, s.gpu) = (middle(|t| t.0), middle(|t| t.1));
            let most = lively(s.each, s.gpu);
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

fn texture(device: &wgpu::Device, size: (u32, u32)) -> Drawn {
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
    Drawn { serial: crate::pages::splats::next_target(), view: t.create_view(&Default::default()), size }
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

/// What a card paints over its flat picture: the texture, its shape, and how much of it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Over {
    pub(super) id: TextureId,
    pub(super) shape: f32,
    pub(super) alpha: f32,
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
        let s = shared.clone();
        let loads = std::thread::Builder::new().name("live cards' splats".into()).spawn(move || load(&s, &folder)); // i18n: not shown
        let (s, c, device, queue) = (shared.clone(), ctx.clone(), gpu.device.clone(), gpu.queue.clone());
        let draws = std::thread::Builder::new().name("live cards".into()).spawn(move || draw(&s, &c, &device, &queue)); // i18n: not shown
        if loads.is_err() || draws.is_err() {
            shared.state.locked().quit = true;
            shared.wake.notify_all();
        }
        Self { shared, shown: HashMap::new(), sizes: HashMap::new(), asks: Vec::new(), asked: Vec::new(), page: Rect::NOTHING, visit: crate::pages::splats::next_target() }
    }

    /// A frame of the page starts, its list seen in `page`.
    pub(super) fn begin(&mut self, page: Rect) {
        self.page = page;
        self.asks.clear();
    }

    /// The card `key` of the reconstructed capture in `dir` (`stamp`: which reconstruction and edits), its picture in `picture`: asks for it and
    /// gives what to paint over its flat picture.
    pub(super) fn card(&mut self, ctx: &egui::Context, gpu: &Handles, key: &str, dir: &Path, stamp: String, picture: Rect) -> Option<Over> {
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
        // It leans as it fades in: it starts as the flat picture is.
        let ask = Ask { key: key.to_owned(), dir: dir.to_owned(), stamp, size: sized.drawn, frame: picture.width() / picture.height().max(1.0), lean: off * LEAN * alpha };
        self.asks.push((off.abs(), ask));
        let n = self.shown.get_mut(key)?;
        n.seen = now;
        (alpha > 0.004).then_some(Over { id: n.id, shape: n.shape, alpha })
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
pub(super) fn cover(picture: Rect, shape: f32, zoom: f32) -> Rect {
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
        Small { g, sky: Some(sky), eye: [1.0, 1.6, 0.0], forward: [0.0, 0.0, 1.0], up: [0.0, 1.0, 0.0], fov_y: 1.0, shape: 16.0 / 9.0, depth: 3.0 }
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
        assert_eq!((back.g.pack(), back.eye, back.depth, back.shape), (s.g.pack(), s.eye, s.depth, s.shape));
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

    /// Leaning, the camera turns about what the picture is of: that stays in its middle, and a card low on the page is seen from above.
    #[test]
    fn a_card_leans_about_what_it_shows() {
        let s = small();
        let subject = [1.0, 1.6, 3.0];
        for lean in [-LEAN, 0.0, LEAN] {
            let cam = s.camera(lean, (320, 180), 16.0 / 9.0);
            let v: [f32; 3] = std::array::from_fn(|k| (0..3).map(|j| cam.r[k][j] * subject[j]).sum::<f32>() + cam.t[k]);
            assert!(v[0].abs() < 1e-3 && v[1].abs() < 1e-3 && (v[2] - 3.0).abs() < 1e-3, "{v:?}");
            assert!((cam.position()[1] - 1.6) * lean >= 0.0);
        }
    }

    /// The slower a card, the fewer are live, down to none.
    #[test]
    fn as_many_cards_are_live_as_there_is_time_for() {
        assert_eq!(lively(0.002, 0.001), MOST);
        assert_eq!(lively(0.02, 0.002), 7);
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
