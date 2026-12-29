//! New Year's Day in the headset: a menu that closes becomes fireworks (`orbiters-fireworks`), whatever effect is chosen. Its tiles draw
//! together into orbs of light, which fly up around the person and burst; three seconds at most, and within a metre of them.
//!
//! A thread of its own with a graphics device of its own draws them, each eye's picture for where the head will be, on one overlay before the
//! eyes. It is made while a menu is up, so that a menu that closes waits for nothing, and gone some time after the last one
//! ([`super::closing::Closing::rest`]). What it shows is a picture: the menu is closed, nothing points at them, and a menu that opens ends
//! them at once.

use super::orbit::pacing::{until_after_vsync, HighResTimer, AFTER_VSYNC};
use super::worlds::interop::{OverlaySide, RenderSide};
use super::worlds::{pacing::prediction, render};
use super::worn::drawn::{Board, Headset};
use super::worn::seen;
use super::worn::view::{Pane, Thrift};
use anyhow::Context as _;
use eframe::wgpu;
use orbiters_character::glam::Vec3;
use orbiters_character::wear::Pose;
use orbiters_core::app_log::fault;
use orbiters_core::locks::*;
use orbiters_fireworks::{shown, vivid, Engine, Eye, Moment, Show, Targets, Tile, MAX_ORBS, MAX_TILES};
use orbiters_openvr::{self as vr, Matrix34};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Where the sheet stands that both eyes' pictures are on, before them, metres: about where the menu was.
const SHEET_AHEAD: f32 = 0.7;
/// The picture reaches this much farther than the eye sees, tangents: a head that turns fast sees it from beside where it was drawn for.
const BEYOND: f32 = 0.05;
/// Sparks are soft: finer than this, pixels a tangent, they gain nothing.
const FINEST: f32 = 760.0;
/// Sizes go by this many pixels.
const STEP: u32 = 64;
/// The atlas of what the menu showed is this wide at most, and as high.
const ATLAS: u32 = 4096;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

const GONE: &str = "SteamVR is gone"; // i18n: not shown (the log)
const OVERLAY_ERROR: &str = "SteamVR overlay error"; // i18n: not shown (the log)

/// A part of the menu as SteamVR shows it.
#[derive(Clone, Debug)]
pub struct Sent {
    /// Its texture's shared handle: good for as long as [`Fireworks`] keeps the texture.
    pub handle: usize,
    pub px: [u32; 2],
    pub at: Matrix34,
    pub width_m: f32,
    /// Its tiles, as [`super::closing::Part::pieces`].
    pub pieces: Vec<[f32; 4]>,
}

#[derive(Default)]
struct Ask {
    headset: Option<Headset>,
    /// A menu closed: which closing it is, and what it was made of.
    close: Option<(u32, Vec<Sent>)>,
    /// A menu is up again: what plays ends.
    stop: bool,
}

/// What it says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Told {
    /// It has all it needs for a closing.
    ready: bool,
    /// The closing whose first picture is there, and the one that is over.
    shows: u32,
    over: u32,
}

#[derive(Default)]
struct Shared {
    ask: Mutex<Ask>,
    bell: Condvar,
    told: Mutex<Told>,
    drop: AtomicBool,
}

pub struct Start {
    pub overlays: vr::OverlaySource,
    pub poses: vr::HeadPoseSource,
    pub luid: Option<u64>,
    /// SteamVR's keys for its overlays begin with this.
    pub key: String,
    pub order: u32,
}

/// How a closing goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Its first picture is not there yet.
    Coming,
    Shows,
    Over,
}

/// The thread, for the overlay's loop.
pub struct Fireworks {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
    closing: u32,
    /// The textures of the menu that closed, for as long as they may be read.
    held: Vec<windows::Win32::Graphics::Direct3D11::ID3D11Texture2D>,
}

impl Fireworks {
    pub fn start(s: Start) -> Self {
        let shared = Arc::new(Shared::default());
        let to = shared.clone();
        let thread = std::thread::Builder::new().name("new-year-fireworks".into()).spawn(move || {
            if let Err(e) = run(s, &to) {
                log_warn!("fireworks in the headset: {e}", e = format!("{e:#}"));
            }
            let mut told = to.told.locked();
            (told.ready, told.over) = (false, u32::MAX);
        });
        let thread = thread.map_err(|e| log_warn!("fireworks in the headset: {e}", e = e)).ok();
        Self { shared, thread, closing: 0, held: Vec::new() }
    }

    pub fn headset(&self, headset: Headset) {
        self.shared.ask.locked().headset = Some(headset);
    }

    pub fn ready(&self) -> bool {
        self.shared.told.locked().ready && !self.ended()
    }

    pub fn ended(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }

    /// A menu made of `parts` closes. `held`: their textures.
    pub fn close(&mut self, parts: Vec<Sent>, held: Vec<windows::Win32::Graphics::Direct3D11::ID3D11Texture2D>) {
        self.closing += 1;
        self.held = held;
        {
            let mut ask = self.shared.ask.locked();
            (ask.close, ask.stop) = (Some((self.closing, parts)), false);
        }
        self.shared.bell.notify_one();
    }

    pub fn stage(&mut self) -> Stage {
        let told = *self.shared.told.locked();
        let stage = if self.ended() || told.over >= self.closing {
            Stage::Over
        } else if told.shows >= self.closing {
            Stage::Shows
        } else {
            Stage::Coming
        };
        if stage != Stage::Coming {
            // (Its first picture is made of a copy.)
            self.held.clear();
        }
        stage
    }

    /// Ends what plays.
    pub fn stop(&mut self) {
        {
            let mut ask = self.shared.ask.locked();
            (ask.close, ask.stop) = (None, true);
        }
        self.shared.bell.notify_one();
    }
}

impl Drop for Fireworks {
    fn drop(&mut self) {
        self.shared.drop.store(true, Ordering::Relaxed);
        self.shared.bell.notify_one();
        if let Some(t) = self.thread.take() {
            // (A graphics driver that hangs, or a program still being made, must not hold the overlay's loop: its end is its own then.)
            let since = Instant::now();
            while !t.is_finished() && since.elapsed() < Duration::from_millis(500) {
                std::thread::sleep(Duration::from_millis(2));
            }
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }
}

/// SteamVR, for the thread.
struct Link {
    overlays: vr::OverlaySource,
    poses: vr::HeadPoseSource,
}

struct Running {
    device: wgpu::Device,
    queue: wgpu::Queue,
    engine: Engine,
    /// By their place among [`shown::closings`]: those made so far.
    shows: Vec<Option<Show>>,
    /// The one played last, and the one a menu closes with next.
    last: Option<usize>,
    next: Option<usize>,
    render: RenderSide,
    overlay_side: OverlaySide,
    board: Board,
    targets: Targets,
    /// Both eyes' picture, drawn before SteamVR's copy of it is written.
    sheet: Option<(wgpu::Texture, wgpu::TextureView)>,
    thrift: Thrift,
    ready: f64,
    poses: Box<[vr::Pose; vr::MAX_DEVICES]>,
}

/// What a menu showed, on this device.
struct Menu {
    picture: wgpu::TextureView,
    tiles: Vec<Tile>,
    orbs: u32,
    eye: [f32; 3],
    ahead: [f32; 3],
    seed: u32,
}

fn run(s: Start, shared: &Shared) -> anyhow::Result<()> {
    let began = Instant::now();
    let Start { overlays, poses, luid, key, order } = s;
    let link = Link { overlays, poses };
    let (adapter, device, queue) = render::device(luid)?;
    let luid = render::adapter_luid(&adapter).ok_or_else(|| fault("the headset's adapter", None, "the headset's adapter"))?; // i18n: not shown (the log)
    let engine = Engine::new(&device, &queue, &[(FORMAT, 1)]);
    let (render, overlay_side) = (RenderSide::new(&device)?, OverlaySide::new(luid)?);
    let board = link.overlays.with(|o| Board::new(o, &format!("{key}.new-year"), "Orbiters", order)).ok_or_else(|| fault(GONE, None, GONE))??; // i18n: not shown (an overlay's name in SteamVR)
    let shows = shown::closings().iter().map(|_| None).collect();
    let mut it = Running {
        device,
        queue,
        engine,
        shows,
        last: None,
        next: None,
        render,
        overlay_side,
        board,
        targets: Targets::default(),
        sheet: None,
        thrift: Thrift::default(),
        ready: 0.004,
        poses: Box::new([vr::Pose::default(); vr::MAX_DEVICES]),
    };
    let ended = it.go(&link, shared, began);
    it.end(&link);
    ended
}

fn chance() -> u32 {
    (orbiters_core::clock::now_ns() as u32 / 101).wrapping_mul(2_654_435_761) >> 8
}

impl Running {
    fn go(&mut self, s: &Link, shared: &Shared, began: Instant) -> anyhow::Result<()> {
        let gone = || shared.drop.load(Ordering::Relaxed);
        let mut first = true;
        while !gone() {
            self.prepare()?;
            shared.told.locked().ready = true;
            if std::mem::take(&mut first) {
                log_info!("fireworks in the headset: ready after {ms} ms", ms = began.elapsed().as_millis()); // i18n: not shown (the log)
            }
            let (closing, parts, headset) = {
                let mut ask = shared.ask.locked();
                loop {
                    if gone() {
                        return Ok(());
                    }
                    if let (Some(headset), Some((closing, parts))) = (ask.headset, ask.close.take()) {
                        break (closing, parts, headset);
                    }
                    ask = shared.bell.wait_timeout(ask, Duration::from_millis(500)).map(|(a, _)| a).unwrap_or_else(|e| e.into_inner().0);
                }
            };
            let played = self.play(s, shared, closing, &parts, &headset);
            self.hide(s);
            shared.told.locked().over = closing;
            played?;
        }
        Ok(())
    }

    /// The firework the next menu closes with: its programs take some tenths of a second to be made, the first time.
    fn prepare(&mut self) -> anyhow::Result<()> {
        let all = shown::closings();
        // (Those the graphics card refuses are passed over.)
        for _ in 0..all.len() {
            let k = *self.next.get_or_insert_with(|| shown::another(self.last, all.len(), chance()));
            if self.shows[k].is_some() {
                return Ok(());
            }
            match self.engine.make(&all[k]) {
                Ok(show) => {
                    self.shows[k] = Some(show);
                    return Ok(());
                }
                Err(e) => {
                    log_warn!("fireworks in the headset: one is left out: {e}", e = e);
                    (self.last, self.next) = (Some(k), None);
                }
            }
        }
        anyhow::bail!("none of them can be drawn here") // i18n: not shown (the log)
    }

    fn play(&mut self, s: &Link, shared: &Shared, closing: u32, parts: &[Sent], headset: &Headset) -> anyhow::Result<()> {
        let asked = Instant::now();
        let Some(k) = self.next.take() else { return Ok(()) };
        self.last = Some(k);
        if !s.poses.poses_at(0.0, &mut self.poses) {
            return Err(fault(GONE, None, GONE));
        }
        let Some(head) = self.poses.first().filter(|p| p.pose_is_valid).map(|p| p.device_to_absolute) else { return Ok(()) };
        let Some(menu) = self.menu(parts, &head)? else { return Ok(()) };
        let secs = shown::closings()[k].secs;
        let timer = HighResTimer::new();
        let (mut since, mut pictures, mut worst): (Option<Instant>, u32, f64) = (None, 0, 0.0);
        let mut coming = asked;
        loop {
            {
                let ask = shared.ask.locked();
                // (Another menu that closed ends this one too: its own are next.)
                if ask.stop || ask.close.is_some() || shared.drop.load(Ordering::Relaxed) {
                    break;
                }
            }
            let t = since.map_or(0.0, |s| s.elapsed().as_secs_f32());
            if t >= secs || (since.is_none() && asked.elapsed() > super::closing::FIRST_FIREWORK_WITHIN) {
                break;
            }
            let vsync = s.poses.time_since_vsync().unwrap_or(0.0);
            timer.sleep(until_after_vsync(headset.hz, vsync, AFTER_VSYNC), true);
            let t = since.map_or(0.0, |s| s.elapsed().as_secs_f32());
            let began = Instant::now();
            if self.picture(s, k, &menu, t, headset)? {
                pictures += 1;
                worst = worst.max(began.elapsed().as_secs_f64());
                if since.is_none() {
                    since = Some(Instant::now());
                    coming = Instant::now();
                    shared.told.locked().shows = closing;
                }
            } else {
                // (SteamVR reads all of them still: the last one stays for a frame.)
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        super::vr_log::line(&format!(
            "closing with fireworks: {}, first picture after {} ms, {pictures} pictures in {:.2} s of {secs:.2}, {:.1} ms at worst, fineness {:.2}", // i18n: not shown (a log's line)
            shown::closings()[k].id,
            coming.duration_since(asked).as_millis(),
            since.map_or(0.0, |s| s.elapsed().as_secs_f32()),
            worst * 1000.0,
            self.thrift.fine(),
        ));
        Ok(())
    }

    /// One picture for both eyes, `t` seconds after the menu closed. False: there was none free to draw into.
    fn picture(&mut self, s: &Link, k: usize, menu: &Menu, t: f32, headset: &Headset) -> anyhow::Result<bool> {
        let began = Instant::now();
        let timing = s.overlays.frame_timing();
        let frame = timing.map(|t| t.frame_index);
        let since = s.poses.time_since_vsync().unwrap_or(0.0);
        if !s.poses.poses_at(prediction(self.ready, 0.0, headset.hz, since, headset.photons, 0.0), &mut self.poses) {
            return Err(fault(GONE, None, GONE));
        }
        let Some(head) = self.poses.first().filter(|p| p.pose_is_valid).map(|p| seen::pose(&p.device_to_absolute)) else { return Ok(false) };
        self.board.tidy(frame, began);
        let pane = Pane { at: head.flipped().of(Pose { at: Vec3::Z * SHEET_AHEAD, ..Pose::HERE }) };
        let at = headset.eyes.map(|e| head.of(e.at).flipped().at);
        let parts = headset.eyes.map(|e| {
            let [l, r, d, u] = e.sides;
            Some([l - BEYOND, r + BEYOND, d - BEYOND, u + BEYOND])
        });
        let per_metre = headset.fine.min(FINEST) * self.thrift.fine() / SHEET_AHEAD;
        let Some((start, need)) = pane.takes(at, parts, per_metre, STEP) else { return Ok(false) };
        let size = self.board.sized(need, began);
        let Some(slot) = self.board.free(&self.device, &self.render, frame, began)? else { return Ok(false) };
        let (sides, middle, wide) = pane.sides(at, start, size, per_metre);
        // The sheet's axes, as SteamVR has them.
        let turned = seen::matrix(pane.at.flipped());
        let axis = |k: usize| [0, 1, 2].map(|row| turned.m[row][k]);
        let eyes = [0, 1].map(|n| {
            let [l, r, d, _] = sides[n];
            Eye {
                rect: [n as u32 * size[0], 0, size[0], size[1]],
                at: Pose { at: at[n], ..Pose::HERE }.flipped().at.to_array(),
                right: axis(0),
                up: axis(1),
                ahead: axis(2).map(|v| -v),
                left: l,
                low: d,
                per: size[0] as f32 / (r - l).max(0.01),
            }
        });
        let both = [2 * size[0], size[1]];
        let extent = wgpu::Extent3d { width: both[0], height: both[1], depth_or_array_layers: 1 };
        if self.sheet.as_ref().is_none_or(|(t, _)| t.size() != extent) {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("new year"), // i18n: not shown (a GPU debug label)
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            self.sheet = Some((texture, view));
        }
        let (Some((sheet, view)), Some(show)) = (self.sheet.as_ref(), self.shows[k].as_ref()) else { return Ok(false) };
        let mut enc = self.device.create_command_encoder(&Default::default());
        let moment = Moment { ahead: menu.ahead, ..Moment::plain(t, menu.seed, menu.eye) };
        self.engine.draw(&mut enc, show, &mut self.targets, &moment, &menu.tiles, menu.orbs, Some(&menu.picture), &eyes, view, both);
        enc.copy_texture_to_texture(sheet.as_image_copy(), self.board.picture(slot).as_image_copy(), extent);
        self.queue.submit([enc.finish()]);
        self.device.poll(wgpu::PollType::wait_indefinitely()).context("the card")?; // i18n: not shown (the log)
        let took = began.elapsed().as_secs_f64();
        let shown = s.overlays.with(|o| -> Result<(), i32> {
            self.board.show(o, slot, &mut self.overlay_side, frame, began)?;
            self.board.place(o, middle, wide)?;
            self.board.set(o, 1.0);
            Ok(())
        });
        match shown {
            None => return Err(fault(GONE, None, GONE)),
            Some(Ok(())) => {}
            Some(Err(code)) => return Err(fault(OVERLAY_ERROR, Some(code as i64), OVERLAY_ERROR)),
        }
        self.ready += (took - self.ready) * 0.1;
        let dropped = timing.is_some_and(|t| t.num_dropped_frames > 0);
        self.thrift.took(took, 1.0 / f64::from(headset.hz.max(1.0)), dropped, began);
        Ok(true)
    }

    /// What the menu showed, taken over: one picture of all its parts, and where in the room its tiles were.
    fn menu(&mut self, parts: &[Sent], head: &Matrix34) -> anyhow::Result<Option<Menu>> {
        let sizes: Vec<_> = parts.iter().map(|p| p.px).collect();
        let (places, size) = shelves(&sizes, ATLAS);
        if places.iter().all(Option::is_none) {
            return Ok(None);
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("the menu that closed"), // i18n: not shown (a GPU debug label)
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        let mut opened = Vec::new();
        for (part, place) in parts.iter().zip(&places) {
            let Some([x, y]) = *place else { continue };
            let from = self.render.open(&self.device, part.handle, part.px)?;
            let to = wgpu::TexelCopyTextureInfo { origin: wgpu::Origin3d { x, y, z: 0 }, ..texture.as_image_copy() };
            enc.copy_texture_to_texture(from.as_image_copy(), to, wgpu::Extent3d { width: part.px[0], height: part.px[1], depth_or_array_layers: 1 });
            opened.push(from);
        }
        let (mut tiles, orbs) = tiles(parts, &places, size);
        // Three lines of each tile's picture tell its colour.
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(orbs.max(1)) * LINES.len() as u64 * u64::from(ROW),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let line = |t: &Tile, n: usize| {
            let x = (t.uv[0] * size[0] as f32) as u32;
            let wide = ((t.uv[2] * size[0] as f32) as u32).clamp(1, (size[0] - x.min(size[0] - 1)).min(ROW / 4));
            (x.min(size[0] - 1), (((t.uv[1] + t.uv[3] * LINES[n]) * size[1] as f32) as u32).min(size[1] - 1), wide)
        };
        for (k, t) in tiles.iter().take(orbs as usize).enumerate() {
            for n in 0..LINES.len() {
                let (x, y, wide) = line(t, n);
                enc.copy_texture_to_buffer(
                    wgpu::TexelCopyTextureInfo { origin: wgpu::Origin3d { x, y, z: 0 }, ..texture.as_image_copy() },
                    wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: ((k * LINES.len() + n) as u64) * u64::from(ROW), bytes_per_row: Some(ROW), rows_per_image: Some(1) } },
                    wgpu::Extent3d { width: wide, height: 1, depth_or_array_layers: 1 },
                );
            }
        }
        self.queue.submit([enc.finish()]);
        buffer.map_async(wgpu::MapMode::Read, .., |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely()).context("the card")?; // i18n: not shown (the log)
        {
            let bytes = buffer.get_mapped_range(..).context("the menu's colours")?; // i18n: not shown (the log)
            for (k, t) in tiles.iter_mut().take(orbs as usize).enumerate() {
                let pixels = (0..LINES.len()).flat_map(|n| {
                    let from = (k * LINES.len() + n) * ROW as usize;
                    bytes[from..from + line(t, n).2 as usize * 4].chunks_exact(4)
                });
                t.color = vivid(mean(pixels));
            }
        }
        drop(opened);
        let look = head.m.map(|row| -row[2]);
        let level = look[0].hypot(look[2]);
        let ahead = if level > 0.05 { [look[0] / level, 0.0, look[2] / level] } else { [0.0, 0.0, -1.0] };
        Ok(Some(Menu { picture: texture.create_view(&Default::default()), tiles, orbs, eye: head.m.map(|row| row[3]), ahead, seed: chance() }))
    }

    fn hide(&mut self, s: &Link) {
        let frame = s.overlays.frame_timing().map(|t| t.frame_index);
        let _ = s.overlays.with(|o| self.board.set(o, 0.0));
        self.board.leave(frame, Instant::now());
    }

    /// Its overlay is SteamVR's no more.
    fn end(mut self, s: &Link) {
        let _ = s.overlays.with(|o| self.board.destroy(o));
        // SteamVR may be reading the last picture still; and the pictures go before the context they are destroyed by is flushed.
        std::thread::sleep(super::worn::drawn::KEPT_FOR);
        self.board.clear();
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        self.overlay_side.flush();
    }
}

/// Where in a tile the lines are that tell its colour, from its top; and the bytes one has room for.
const LINES: [f32; 3] = [0.2, 0.55, 0.88];
const ROW: u32 = 4 * 1024;

/// The colour most of it has, in the screen's own values: what is not there, or hardly, has no say.
fn mean<'a>(pixels: impl Iterator<Item = &'a [u8]>) -> [f32; 3] {
    let (mut sum, mut all) = ([0.0f32; 3], 0.0);
    for p in pixels.filter(|p| p[3] > 40) {
        (0..3).for_each(|k| sum[k] += f32::from(p[k]) / f32::from(p[3]));
        all += 1.0;
    }
    if all == 0.0 { [0.5; 3] } else { sum.map(|s| (s / all).min(1.0)) }
}

/// Pictures of these sizes side by side on shelves no wider than `most`: where each is, and how large all of it is. None for one there is no
/// room for.
fn shelves(sizes: &[[u32; 2]], most: u32) -> (Vec<Option<[u32; 2]>>, [u32; 2]) {
    let mut order: Vec<usize> = (0..sizes.len()).filter(|k| sizes[*k].iter().all(|v| (1..=most).contains(v))).collect();
    order.sort_by_key(|k| std::cmp::Reverse(sizes[*k][1]));
    let mut places = vec![None; sizes.len()];
    let (mut x, mut y, mut high, mut all) = (0, 0, 0, [1, 1]);
    for k in order {
        let [w, h] = sizes[k];
        if x + w > most {
            (x, y, high) = (0, y + high, 0);
        }
        if y + h > most {
            continue;
        }
        places[k] = Some([x, y]);
        x += w;
        high = high.max(h);
        all = [all[0].max(x), all[1].max(y + h)];
    }
    (places, all)
}

/// The menu's tiles where they stood, the largest first when there are too many, and how many of them become orbs; then the parts they lay on.
fn tiles(parts: &[Sent], places: &[Option<[u32; 2]>], size: [u32; 2]) -> (Vec<Tile>, u32) {
    let tile = |part: &Sent, [px, py]: [u32; 2], [l, t, r, b]: [f32; 4], round: f32| {
        let m = &part.at.m;
        let high = part.width_m * part.px[1] as f32 / part.px[0] as f32;
        let (x, y) = (((l + r) * 0.5 - 0.5) * part.width_m, (0.5 - (t + b) * 0.5) * high);
        let (wide, tall) = ((r - l) * part.width_m * 0.5, (b - t) * high * 0.5);
        Tile {
            at: [0, 1, 2].map(|k| m[k][0] * x + m[k][1] * y + m[k][3]),
            wide,
            right: [0, 1, 2].map(|k| m[k][0]),
            high: tall,
            up: [0, 1, 2].map(|k| m[k][1]),
            round: wide.min(tall) * round,
            color: [1.0; 3],
            // The picture has its own shape: what is empty in it stays empty.
            look: 1.0,
            uv: [
                (px as f32 + l * part.px[0] as f32) / size[0] as f32,
                (py as f32 + t * part.px[1] as f32) / size[1] as f32,
                (r - l) * part.px[0] as f32 / size[0] as f32,
                (b - t) * part.px[1] as f32 / size[1] as f32,
            ],
        }
    };
    let there = || parts.iter().zip(places).filter_map(|(part, place)| Some((part, (*place)?)));
    let mut orbs: Vec<Tile> = there().flat_map(|(part, place)| part.pieces.iter().map(move |r| tile(part, place, *r, 0.2))).collect();
    orbs.sort_by(|a, b| (b.wide * b.high).total_cmp(&(a.wide * a.high)));
    orbs.truncate(MAX_ORBS as usize);
    let count = orbs.len();
    orbs.extend(there().map(|(part, place)| tile(part, place, [0.0, 0.0, 1.0, 1.0], 0.0)).take(MAX_TILES - count));
    (orbs, count as u32)
}
