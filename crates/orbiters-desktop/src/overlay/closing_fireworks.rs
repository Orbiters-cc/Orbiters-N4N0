//! A menu that closes in the headset becomes fireworks (`orbiters-fireworks`): on New Year's Day, whatever effect is chosen, and with one of them chosen. Its tiles draw
//! together into orbs of light, which fly up around the person and burst; three seconds at most, and within a metre of them.
//!
//! A thread of its own with a graphics device of its own draws them, each eye's picture for where the head will be, on one overlay before the
//! eyes. It is made while a menu is up, so that a menu that closes waits for nothing, and gone some time after the last one
//! ([`super::closing::Closing::rest`]). What it shows is a picture: the menu is closed, nothing points at them, and a menu that opens ends
//! them at once.

use super::fireworks_stage::{ahead_of, chance, let_go, Link, Stage3d, FINEST, GONE};
use super::orbit::pacing::HighResTimer;
use super::worn::drawn::{next_turn, Headset};
use anyhow::Context as _;
use eframe::wgpu;
use orbiters_core::app_log::fault;
use orbiters_core::locks::*;
use orbiters_fireworks::{shown, vivid, Moment, Show, Tile, MAX_ORBS, MAX_TILES};
use orbiters_openvr::{self as vr, Matrix34};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// The atlas of what the menu showed is this wide at most, and as high.
const ATLAS: u32 = 4096;

/// A part of the menu as SteamVR shows it.
#[derive(Clone, Debug)]
pub struct Sent {
    /// Its texture's shared handle: good for as long as [`Fireworks`] keeps the texture.
    pub handle: usize,
    pub px: [u32; 2],
    pub at: Matrix34,
    pub width_m: f32,
    /// How much of a full turn its width goes round: 0, flat.
    pub bend: f32,
    /// Its tiles, as [`super::closing::Part::pieces`].
    pub pieces: Vec<[f32; 4]>,
}

#[derive(Default)]
struct Ask {
    headset: Option<Headset>,
    /// A menu closed: which closing it is, what it was made of, and the one firework it is to have, if not the next in turn.
    close: Option<(u32, Vec<Sent>, Option<usize>)>,
    /// A menu is up again: what plays ends.
    stop: bool,
    /// The one firework menus close with now: no other is made.
    only: Option<usize>,
}

/// What it says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Told {
    /// It has all it needs for a closing, and is not busy making another firework.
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
                if !super::slots::is_full(&e) {
                    log_warn!("fireworks in the headset: {e:#}", e = e);
                }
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

    /// Menus close with this one from now on, or with each in turn.
    pub fn only(&self, only: Option<usize>) {
        if std::mem::replace(&mut self.shared.ask.locked().only, only) != only {
            self.shared.bell.notify_one();
        }
    }

    pub fn ready(&self) -> bool {
        self.shared.told.locked().ready && !self.ended()
    }

    pub fn ended(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }

    /// A menu made of `parts` closes. `held`: their textures. `only`: with this firework, not the next in turn.
    pub fn close(&mut self, parts: Vec<Sent>, only: Option<usize>, held: Vec<windows::Win32::Graphics::Direct3D11::ID3D11Texture2D>) {
        self.closing += 1;
        self.held = held;
        {
            let mut ask = self.shared.ask.locked();
            (ask.close, ask.stop) = (Some((self.closing, parts, only)), false);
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
            let_go(t);
        }
    }
}

struct Running {
    stage: Stage3d,
    /// By their place among [`shown::closings`]: those made so far, or refused by the graphics card.
    shows: Vec<Option<Option<Show>>>,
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
    let mut it = Running::new(&link, luid, &key, order)?;
    let ended = it.go(&link, shared, began);
    it.stage.end(&link);
    ended
}

/// The closing that is next in turn: they come one after another in the order of [`shown::closings`], whichever menu closes, and go on where
/// they stood when the app starts again.
static TURN: Mutex<Option<usize>> = Mutex::new(None);

fn turn_file() -> std::path::PathBuf {
    orbiters_core::paths::cache_dir().join("new-year-turn")
}

fn turn() -> usize {
    let of = shown::closings().len().max(1);
    *TURN.locked().get_or_insert_with(|| std::fs::read_to_string(turn_file()).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0)) % of
}

/// Closing `k` was seen: the one after it is next.
fn had(k: usize) {
    let next = (k + 1) % shown::closings().len().max(1);
    *TURN.locked() = Some(next);
    // (Lost, they begin again with the first.)
    let _ = orbiters_core::paths::write_cache_file(&turn_file(), next.to_string().as_bytes());
}

impl Running {
    fn new(s: &Link, luid: Option<u64>, key: &str, order: u32) -> anyhow::Result<Self> {
        let stage = Stage3d::new(s, luid, &format!("{key}.new-year"), order)?; // i18n: not shown (an overlay's name in SteamVR)
        Ok(Self { stage, shows: shown::closings().iter().map(|_| None).collect() })
    }

    fn go(&mut self, s: &Link, shared: &Shared, began: Instant) -> anyhow::Result<()> {
        let gone = || shared.drop.load(Ordering::Relaxed);
        let of = self.shows.len();
        while !gone() {
            let asked = {
                let mut ask = shared.ask.locked();
                match (ask.headset, ask.close.take()) {
                    (Some(headset), Some(close)) => Some((close, headset)),
                    (_, close) => {
                        ask.close = close;
                        None
                    }
                }
            };
            if let Some(((closing, parts, only), headset)) = asked {
                // (One the graphics card refuses, or that is not made yet, is passed over.)
                let from = only.unwrap_or_else(turn);
                let k = (0..of).map(|n| (from + n) % of).find(|k| matches!(self.shows[*k], Some(Some(_))));
                let played = k.map_or(Ok(false), |k| self.play(s, shared, k, closing, &parts, &headset));
                self.stage.hide(s);
                shared.told.locked().over = closing;
                if let (true, None, Some(k)) = (played?, only, k) {
                    had(k);
                }
                continue;
            }
            // Those not made yet, the next in turn first: each takes the graphics card some tenths of a second, once.
            let only = shared.ask.locked().only.filter(|k| *k < of);
            let wanted: Vec<usize> = only.map_or_else(|| { let next = turn(); (0..of).map(|n| (next + n) % of).collect() }, |k| vec![k]);
            if let Some(k) = wanted.iter().copied().find(|k| self.shows[*k].is_none()) {
                // (Not ready meanwhile: a menu that closes then disappears at once, instead of waiting for fireworks that come too late.)
                shared.told.locked().ready = false;
                self.make(k);
                let some = self.shows.iter().any(|s| matches!(s, Some(Some(_))));
                shared.told.locked().ready = some;
                if some && wanted.iter().all(|k| self.shows[*k].is_some()) {
                    log_info!("fireworks in the headset: ready after {ms} ms", ms = began.elapsed().as_millis()); // i18n: not shown (the log)
                }
                continue;
            }
            anyhow::ensure!(self.shows.iter().any(|s| matches!(s, Some(Some(_)))), "none of them can be drawn here"); // i18n: not shown (the log)
            let ask = shared.ask.locked();
            if ask.close.is_none() || ask.headset.is_none() {
                drop(shared.bell.wait_timeout(ask, Duration::from_millis(500)));
            }
        }
        Ok(())
    }

    fn make(&mut self, k: usize) {
        let made = self.stage.engine.make(&shown::closings()[k]);
        self.shows[k] = Some(made.map_err(|e| log_warn!("fireworks in the headset: one is left out: {e}", e = crate::closing_look::refusal(&e))).ok());
    }

    /// Firework `k` of what closed. Whether any of it was seen.
    fn play(&mut self, s: &Link, shared: &Shared, k: usize, closing: u32, parts: &[Sent], headset: &Headset) -> anyhow::Result<bool> {
        let asked = Instant::now();
        if !s.poses.poses_at(0.0, &mut self.stage.poses) {
            return Err(fault(GONE, None, GONE));
        }
        let Some(head) = self.stage.poses.first().filter(|p| p.pose_is_valid).map(|p| p.device_to_absolute) else { return Ok(false) };
        let Some(menu) = self.menu(parts, &head)? else { return Ok(false) };
        let secs = shown::closings()[k].secs;
        let timer = HighResTimer::new();
        let (mut since, mut pictures, mut worst): (Option<Instant>, u32, f64) = (None, 0, 0.0);
        let (mut coming, mut turn, mut before) = (asked, None::<Instant>, None);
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
            timer.sleep(next_turn(headset.hz, vsync, turn.map(|t| t.elapsed().as_secs_f32())), true);
            let t = since.map_or(0.0, |s| s.elapsed().as_secs_f32());
            let began = Instant::now();
            turn = Some(began);
            if self.picture(s, k, &menu, t, headset)? {
                pictures += 1;
                worst = worst.max(began.elapsed().as_secs_f64());
                if since.is_none() {
                    since = Some(Instant::now());
                    coming = Instant::now();
                    before = Some(self.stage.counts());
                    shared.told.locked().shows = closing;
                }
            } else {
                // (SteamVR reads all of them still: the last one stays for a frame.)
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        super::vr_log::line(&format!(
            "closing with fireworks: {}, first picture after {} ms, {pictures} pictures in {:.2} s of {secs:.2}, {:.1} ms at worst, fineness {:.2}, {}", // i18n: not shown (a log's line)
            shown::closings()[k].id,
            coming.duration_since(asked).as_millis(),
            since.map_or(0.0, |s| s.elapsed().as_secs_f32()),
            worst * 1000.0,
            self.stage.thrift.fine(),
            self.stage.since(before.unwrap_or_else(|| self.stage.counts())),
        ));
        Ok(since.is_some())
    }

    /// One picture for both eyes, `t` seconds after the menu closed. False: there was none free to draw into.
    fn picture(&mut self, s: &Link, k: usize, menu: &Menu, t: f32, headset: &Headset) -> anyhow::Result<bool> {
        let Some(show) = self.shows[k].as_ref().and_then(Option::as_ref) else { return Ok(false) };
        let moment = Moment { ahead: menu.ahead, ..Moment::plain(t, menu.seed, menu.eye) };
        self.stage.picture(s, headset, FINEST, |engine, enc, targets, eyes, to, size| engine.draw(enc, show, targets, &moment, &menu.tiles, menu.orbs, Some(&menu.picture), eyes, to, size))
    }

    /// What the menu showed, taken over: one picture of all its parts, and where in the room its tiles were.
    fn menu(&mut self, parts: &[Sent], head: &Matrix34) -> anyhow::Result<Option<Menu>> {
        let sizes: Vec<_> = parts.iter().map(|p| p.px).collect();
        let (places, size) = shelves(&sizes, ATLAS);
        if places.iter().all(Option::is_none) {
            return Ok(None);
        }
        let texture = self.stage.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("the menu that closed"), // i18n: not shown (a GPU debug label)
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let mut enc = self.stage.device.create_command_encoder(&Default::default());
        let mut opened = Vec::new();
        for (part, place) in parts.iter().zip(&places) {
            let Some([x, y]) = *place else { continue };
            let from = self.stage.render.open(&self.stage.device, part.handle, part.px)?;
            let to = wgpu::TexelCopyTextureInfo { origin: wgpu::Origin3d { x, y, z: 0 }, ..texture.as_image_copy() };
            enc.copy_texture_to_texture(from.as_image_copy(), to, wgpu::Extent3d { width: part.px[0], height: part.px[1], depth_or_array_layers: 1 });
            opened.push(from);
        }
        let (mut tiles, orbs) = tiles(parts, &places, size);
        // Three lines of each tile's picture tell its colour.
        let buffer = self.stage.device.create_buffer(&wgpu::BufferDescriptor {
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
        self.stage.queue.submit([enc.finish()]);
        buffer.map_async(wgpu::MapMode::Read, .., |_| {});
        self.stage.device.poll(wgpu::PollType::wait_indefinitely()).context("the card")?; // i18n: not shown (the log)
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
        Ok(Some(Menu { picture: texture.create_view(&Default::default()), tiles, orbs, eye: head.m.map(|row| row[3]), ahead: ahead_of(head), seed: chance() }))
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
        let high = part.width_m * part.px[1] as f32 / part.px[0] as f32;
        let (x, y) = (((l + r) * 0.5 - 0.5) * part.width_m, (0.5 - (t + b) * 0.5) * high);
        let (wide, tall) = ((r - l) * part.width_m * 0.5, (b - t) * high * 0.5);
        let m = &crate::space::compose(&part.at, &crate::closing_look::layout::on_face(x, y, part.width_m, part.bend)).m;
        Tile {
            at: [0, 1, 2].map(|k| m[k][3]),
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
    // (What is bent is bent here too, strip by strip.)
    let strips = |bend: f32| if bend > 0.0 { STRIPS } else { 1 };
    orbs.extend(there().flat_map(|(part, place)| (0..strips(part.bend)).map(move |n| tile(part, place, [n as f32 / strips(part.bend) as f32, 0.0, (n + 1) as f32 / strips(part.bend) as f32, 1.0], 0.0))).take(MAX_TILES - count));
    (orbs, count as u32)
}

/// A bent part is this many flat ones side by side: two and a half metres bent the most are then never 6 mm out.
const STRIPS: usize = 6;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::floating::screen::stand_in::ONE_TEST;
    use orbiters_openvr::stand_in;

    #[test]
    fn a_menu_s_parts_find_room_side_by_side() {
        let sizes = [[300, 100], [400, 200], [0, 5], [500, 50], [2000, 10]];
        let (places, all) = shelves(&sizes, 800);
        assert!(places[2].is_none() && places[4].is_none(), "one that is empty, and one too wide");
        let there: Vec<_> = (0..5).filter_map(|k| places[k].map(|p| (p, sizes[k]))).collect();
        assert_eq!(there.len(), 3);
        for (n, (a, s)) in there.iter().enumerate() {
            assert!((0..2).all(|k| a[k] + s[k] <= all[k] && all[k] <= 800));
            for (b, t) in &there[n + 1..] {
                assert!((0..2).any(|k| a[k] + s[k] <= b[k] || b[k] + t[k] <= a[k]), "{a:?} {s:?} over {b:?} {t:?}");
            }
        }
        // Too high for all of them: what fits is there.
        let (places, all) = shelves(&[[700, 500], [700, 400]], 800);
        assert_eq!((places, all), (vec![Some([0, 0]), None], [700, 500]));
    }

    /// One after another and round again, and from there on when the app was started again. (The test process has a cache folder of its own.)
    #[test]
    fn they_come_in_turn_over_a_restart_too() {
        let _alone = alone();
        let of = shown::closings().len();
        *TURN.locked() = Some(0);
        let mut seen = vec![];
        for n in 0..2 * of + 1 {
            seen.push(turn());
            had(turn());
            if n % 3 == 1 {
                *TURN.locked() = None; // The app starts again.
            }
        }
        assert_eq!(seen, (0..2 * of + 1).map(|n| n % of).collect::<Vec<_>>());
        std::fs::write(turn_file(), "gone wrong").unwrap();
        *TURN.locked() = None;
        assert_eq!(turn(), 0);
    }

    fn part(at: Matrix34, pieces: Vec<[f32; 4]>) -> Sent {
        Sent { handle: 0, px: [400, 200], at, width_m: 0.8, bend: 0.0, pieces }
    }

    #[test]
    fn a_tile_is_where_the_menu_had_it_and_never_too_many() {
        let at = Matrix34 { m: [[1.0, 0.0, 0.0, 0.1], [0.0, 1.0, 0.0, 1.5], [0.0, 0.0, 1.0, -0.7]] };
        let (all, orbs) = tiles(&[part(at, vec![[0.0, 0.0, 0.25, 0.5], [0.5, 0.0, 1.0, 1.0]])], &[Some([0, 0])], [400, 400]);
        assert_eq!((all.len(), orbs), (3, 2), "its tiles, then what they lay on");
        let near = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
        assert!(near(&all[0].at, &[0.3, 1.5, -0.7]) && near(&[all[0].wide, all[0].high], &[0.2, 0.2]), "the larger first: {:?}", all[0]);
        assert!(near(&all[1].at, &[-0.2, 1.6, -0.7]) && near(&all[1].uv, &[0.0, 0.0, 0.25, 0.25]), "{:?}", all[1]);
        assert!(near(&all[2].uv, &[0.0, 0.0, 1.0, 0.5]) && all[2].round == 0.0);
        // Bent, its sides are nearer and turned, and what they lay on is in strips.
        let (all, orbs) = tiles(&[Sent { bend: 0.1, ..part(at, vec![[0.0, 0.0, 0.25, 1.0], [0.4, 0.0, 0.6, 1.0]]) }], &[Some([0, 0])], [400, 400]);
        assert_eq!((all.len(), orbs), (2 + STRIPS, 2));
        assert!(all[0].at[2] > -0.67 && all[0].right[2] < -0.1 && (all[1].at[2] + 0.7).abs() < 1e-5, "{:?}", &all[..2]);
        assert!((all[2..].iter().map(|t| t.uv[2]).sum::<f32>() - 1.0).abs() < 1e-5);
        let many = part(at, (0..60).map(|k| [k as f32 / 60.0, 0.0, (k as f32 + 1.0) / 60.0, 1.0]).collect());
        let (all, orbs) = tiles(&vec![many; 30], &[Some([0, 0]); 30], [400, 400]);
        assert!(orbs == MAX_ORBS && all.len() == MAX_TILES);
    }

    #[test]
    fn a_tile_has_the_colour_of_what_is_there() {
        assert_eq!(mean([[200u8, 100, 0, 255], [0, 0, 0, 0], [200, 100, 0, 255]].iter().map(|p| &p[..])), [200.0 / 255.0, 100.0 / 255.0, 0.0]);
        assert_eq!(mean(std::iter::empty()), [0.5; 3]);
    }

    /// The stand-in of SteamVR is the process's own: one test at a time.
    struct Alone {
        was: [Matrix34; 3],
        _one: std::sync::MutexGuard<'static, ()>,
    }
    fn alone() -> Alone {
        let one = ONE_TEST.locked();
        Alone { was: *stand_in::controls().poses.locked(), _one: one }
    }
    impl Drop for Alone {
        fn drop(&mut self) {
            *stand_in::controls().poses.locked() = self.was;
        }
    }

    /// With `ORBITERS_NEW_YEAR_PICTURES` naming a folder, what SteamVR has is kept there to look at.
    fn keep(name: &str, pixels: &[u8], [w, h]: [u32; 2]) {
        let Some(folder) = std::env::var_os("ORBITERS_NEW_YEAR_PICTURES").map(std::path::PathBuf::from) else { return };
        let rgb: Vec<u8> = pixels.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        image::save_buffer(folder.join(name), &rgb, w, h, image::ExtendedColorType::Rgb8).unwrap();
    }

    /// The menu's picture is taken over from the device that drew it, and each eye is shown it where it stood; at the end nothing is left, and
    /// all of it stays within the length an effect may have.
    #[test]
    fn each_eye_sees_the_menu_where_it_stood_become_fireworks() {
        const DRAWS: [u32; 6] = [11, 2_222, 333_333, 44_444, 5_555_555, 606];
        let _alone = alone();
        let client = vr::Client::connect_stand_in().unwrap();
        let link = Link { overlays: client.overlay_source().unwrap(), poses: client.head_pose_source() };
        *stand_in::controls().poses.locked() = [[0.0, 1.6, 0.0], [-0.2, 1.1, -0.35], [0.2, 1.1, -0.35]].map(|[x, y, z]| Matrix34 { m: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, z]] });
        let Ok(mut it) = Running::new(&link, None, "test.eyes", 12) else { return };
        // The menu: two tiles of one colour each, on a texture of the kind SteamVR is handed.
        let (w, h) = (640u32, 320u32);
        let (texture, _face) = it.stage.render.fresh_of(&it.stage.device, [w, h]).unwrap();
        let rgba: Vec<u8> = (0..w * h).flat_map(|k| if k % w < w / 2 { [240, 60, 40, 255] } else { [40, 90, 240, 255] }).collect();
        it.stage.queue.write_texture(texture.as_image_copy(), &rgba, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) }, texture.size());
        it.stage.queue.submit([]);
        it.stage.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let Some(handle) = _face.handle() else { return };
        let at = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.6], [0.0, 0.0, 1.0, -0.8]] };
        let sent = Sent { handle, px: [w, h], at, width_m: 0.6, bend: 0.0, pieces: vec![[0.0, 0.0, 0.48, 1.0], [0.52, 0.0, 1.0, 1.0]] };
        let head = stand_in::controls().poses.locked()[0];
        let mut menu = it.menu(&[sent], &head).unwrap().expect("a menu");
        assert_eq!((menu.orbs, menu.tiles.len()), (2, 3));
        let [red, blue] = [0, 1].map(|k| menu.tiles.iter().take(2).find(|t| (t.at[0] > 0.0) == (k == 1)).unwrap().color);
        assert!(red[0] > 3.0 * red[2] && blue[2] > 3.0 * blue[0], "{red:?} {blue:?}");
        let headset = super::super::worn::headset(&client, Some(90.0));
        for k in 0..shown::closings().len() {
            it.make(k);
            assert!(matches!(it.shows[k], Some(Some(_))), "{}: the card refuses it", shown::closings()[k].id);
            let secs = shown::closings()[k].secs;
            assert!((1.0..=3.0).contains(&secs));
            for (n, t) in [0.0, 0.35 * secs, 0.7 * secs, secs].into_iter().enumerate() {
                // (Two orbs fly wherever chance sends them, also past the sides of what an eye sees: some draws, always the same ones, are
                // looked at together.)
                let mut light = [0.0; 2];
                for seed in DRAWS {
                    menu.seed = seed;
                    let until = Instant::now() + Duration::from_secs(5);
                    while !it.picture(&link, k, &menu, t, &headset).unwrap() {
                        assert!(Instant::now() < until, "no picture was free");
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    let (pixels, size) = it.stage.board.read(&it.stage.overlay_side).unwrap();
                    if seed == DRAWS[0] {
                        keep(&format!("vr-{}-{n}.png", shown::closings()[k].id), &pixels, size);
                    }
                    let eye = |e: u32| {
                        let half = size[0] / 2;
                        (0..size[1]).flat_map(move |y| (0..half).map(move |x| ((y * size[0] + e * half + x) * 4) as usize)).map(|o| pixels[o..o + 3].iter().map(|v| u64::from(*v)).sum::<u64>()).sum::<u64>() as f64 / f64::from(half * size[1])
                    };
                    (0..2).for_each(|e| light[e] += eye(e as u32));
                }
                if n == 3 {
                    assert!(light.iter().all(|l| *l < 0.5), "{} at its end: {light:?}", shown::closings()[k].id);
                } else {
                    assert!(light.iter().all(|l| *l > 0.05), "{} at {t:.2} s: {light:?}", shown::closings()[k].id);
                    assert!((light[0] - light[1]).abs() < 0.35 * light[0].max(light[1]) + 0.1, "both eyes see it: {light:?}");
                }
            }
        }
        it.stage.end(&link);
        assert!(!stand_in::controls().overlays().iter().any(|(k, up, _)| k.contains("test.eyes") && *up));
    }
}
