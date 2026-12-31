//! The New Year's fireworks among the closing effects' small pictures ([`super::preview`]): the small menu, and what a menu in the headset closes into, seen
//! from three metres behind the person, so that all of it is in the picture. A thread with a graphics device of its own draws them, since making one takes
//! some tenths of a second. It goes with the page, and by itself once nothing was asked of it for a while.

use eframe::wgpu;
use egui::{Color32, ColorImage};
use orbiters_fireworks::{shown, vivid, Engine, Eye, Moment, Show, Targets, Tile};
use orbiters_ui::offscreen::{backend_options, block_on};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::Duration;

/// With nothing to draw it ends after this long. (Longer than the other effects' device: another firework pointed at should play at once.)
const IDLE: Duration = Duration::from_secs(15);
/// Metres a unit of the picture where the small menu stands: it is as wide there as two of the real ones, for the fireworks round it to be seen.
const UNIT_M: f32 = 1.6 / super::preview::SIZE[0];
/// The person's eyes, how far before them the menu stands and how much higher its middle is; and from how far the picture is taken.
const PERSON: [f32; 3] = [0.0, 1.6, 0.0];
const AHEAD_M: f32 = 0.6;
const RAISED_M: f32 = 0.055;
const FROM_M: f32 = 3.0;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// The same draw of the fireworks every time.
const SEED: u32 = 7;

/// The small menu the fireworks are made of.
pub struct Menu {
    /// Its picture, premultiplied, and how large that is.
    pub rgba: Vec<u8>,
    pub px: [u32; 2],
    /// Where it lies in the whole picture, in units: left, top, width, height.
    pub at: [f32; 4],
    /// What of it becomes an orb each: left, top, right and bottom in it, in units.
    pub pieces: Vec<[f32; 4]>,
}

pub enum Said {
    Picture(ColorImage),
    /// Nothing was asked of it for long: it ended, and another begins with the next that is asked.
    Rested,
    /// This computer cannot draw them: at what, in the source's own words, and what was said.
    Refused(&'static str, String),
}

/// The thread.
pub struct Lights {
    ask: Sender<(usize, f32)>,
    hear: Receiver<Said>,
}

impl Lights {
    /// `size`: of the pictures, in pixels.
    pub fn start(size: [u32; 2], menu: Menu) -> Self {
        let ((ask, asked), (say, hear)) = (channel::<(usize, f32)>(), channel());
        std::thread::spawn(move || {
            let mut stage = match Stage::new(size, menu) {
                Ok(stage) => stage,
                Err((at, e)) => return drop(say.send(Said::Refused(at, e))),
            };
            loop {
                let said = match asked.recv_timeout(IDLE) {
                    Ok((k, at)) => stage.picture(k, at).map_or_else(|(at, e)| Said::Refused(at, e), Said::Picture),
                    Err(RecvTimeoutError::Timeout) => Said::Rested,
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                let goes_on = matches!(said, Said::Picture(_));
                if say.send(said).is_err() || !goes_on {
                    return;
                }
            }
        });
        Self { ask, hear }
    }

    /// One whose thread rested and ended.
    #[cfg(test)]
    pub fn rested() -> Self {
        let ((ask, _), (say, hear)) = (channel(), channel());
        say.send(Said::Rested).unwrap();
        Self { ask, hear }
    }

    /// The `k`th of [`shown::closings`], `at` seconds after the menu closed: one answer comes of it ([`Lights::heard`]).
    pub fn draw(&self, k: usize, at: f32) {
        // (Had it just ended, that is what is heard.)
        let _ = self.ask.send((k, at));
    }

    pub fn heard(&self) -> Option<Said> {
        match self.hear.try_recv() {
            Ok(said) => Some(said),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Said::Refused("their thread", "it stopped".into())), // i18n: not shown (a log's line)
        }
    }
}

struct Stage {
    device: wgpu::Device,
    queue: wgpu::Queue,
    engine: Engine,
    shows: Vec<Option<Show>>,
    targets: Targets,
    menu: wgpu::TextureView,
    tiles: Vec<Tile>,
    orbs: u32,
    eye: Eye,
    size: [u32; 2],
    target: wgpu::Texture,
    read: wgpu::Buffer,
    /// Bytes from one row to the next in `read`.
    row: u32,
}

impl Stage {
    fn new(size: [u32; 2], menu: Menu) -> Result<Self, (&'static str, String)> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12,
            flags: wgpu::InstanceFlags::default().with_env(),
            backend_options: backend_options(),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() })).map_err(|e| ("no adapter", e.to_string()))?; // i18n: not shown (a log's line)
        let desc = wgpu::DeviceDescriptor { label: Some("closing previews"), required_limits: adapter.limits(), memory_hints: crate::gpu::WINDOW_MEMORY, ..Default::default() }; // i18n: not shown (a GPU debug label)
        let (device, queue) = block_on(adapter.request_device(&desc)).map_err(|e| ("no device", e.to_string()))?; // i18n: not shown (a log's line)
        let texture = |size: [u32; 2], format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let picture = texture(menu.px, wgpu::TextureFormat::Rgba8UnormSrgb, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        queue.write_texture(picture.as_image_copy(), &menu.rgba, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(menu.px[0] * 4), rows_per_image: Some(menu.px[1]) }, picture.size());
        let target = texture(size, FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let row = (size[0] * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let read = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(row) * u64::from(size[1]), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let (tiles, orbs) = tiles(&menu);
        Ok(Self {
            engine: Engine::new(&device, &queue, &[(FORMAT, 1)]),
            shows: shown::closings().iter().map(|_| None).collect(),
            targets: Targets::default(),
            menu: picture.create_view(&Default::default()),
            tiles,
            orbs,
            eye: eye(size, menu.at),
            size,
            target,
            read,
            row,
            device,
            queue,
        })
    }

    fn picture(&mut self, k: usize, at: f32) -> Result<ColorImage, (&'static str, String)> {
        let (Some(variant), Some(show)) = (shown::closings().get(k), self.shows.get_mut(k)) else { return Err(("no such firework", k.to_string())) }; // i18n: not shown (a log's line)
        let show = match show {
            Some(show) => show,
            empty => empty.insert(self.engine.make(variant).map_err(|e| ("its programs", e))?), // i18n: not shown (a log's line)
        };
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.engine.draw(&mut enc, show, &mut self.targets, &Moment::plain(at, SEED, PERSON), &self.tiles, self.orbs, Some(&self.menu), &[self.eye], &self.target.create_view(&Default::default()), self.size);
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(self.row), rows_per_image: Some(self.size[1]) };
        enc.copy_texture_to_buffer(self.target.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &self.read, layout }, self.target.size());
        self.queue.submit([enc.finish()]);
        self.read.map_async(wgpu::MapMode::Read, .., |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| ("the card", e.to_string()))?; // i18n: not shown (a log's line)
        let [w, h] = self.size.map(|v| v as usize);
        let mut pixels = Vec::with_capacity(w * h);
        {
            let bytes = self.read.get_mapped_range(..).map_err(|e| ("the picture", e.to_string()))?; // i18n: not shown (a log's line)
            for y in 0..h {
                let row = &bytes[y * self.row as usize..][..w * 4];
                pixels.extend(row.chunks_exact(4).map(|p| Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3])));
            }
        }
        self.read.unmap();
        Ok(ColorImage::new([w, h], pixels))
    }
}

/// The middle of the small menu in the room.
const MIDDLE: [f32; 3] = [PERSON[0], PERSON[1] + RAISED_M, PERSON[2] - AHEAD_M];

/// Where the picture is taken from: the small menu, `at` its place in it, is there where it stands.
fn eye(size: [u32; 2], at: [f32; 4]) -> Eye {
    let whole = super::preview::SIZE;
    let from = [MIDDLE[0] + (whole[0] * 0.5 - at[0] - at[2] * 0.5) * UNIT_M, MIDDLE[1] - (whole[1] * 0.5 - at[1] - at[3] * 0.5) * UNIT_M, MIDDLE[2] + FROM_M];
    Eye::plain(size, from, 0.0, 0.0, 2.0 * (whole[1] * UNIT_M * 0.5 / FROM_M).atan().to_degrees())
}

/// The menu's pieces, each in its own colour, then the whole of it under them; and how many pieces.
fn tiles(menu: &Menu) -> (Vec<Tile>, u32) {
    let [_, _, w, h] = menu.at;
    let tile = |[l, t, r, b]: [f32; 4], round: f32, color: [f32; 3]| {
        let (wide, high) = ((r - l) * UNIT_M * 0.5, (b - t) * UNIT_M * 0.5);
        Tile {
            at: [MIDDLE[0] + ((l + r) * 0.5 - w * 0.5) * UNIT_M, MIDDLE[1] - ((t + b) * 0.5 - h * 0.5) * UNIT_M, MIDDLE[2]],
            wide,
            right: [1.0, 0.0, 0.0],
            high,
            up: [0.0, 1.0, 0.0],
            round: wide.min(high) * round,
            color,
            look: 1.0,
            uv: [l / w, t / h, (r - l) / w, (b - t) / h],
        }
    };
    let mut out: Vec<Tile> = menu.pieces.iter().map(|p| tile(*p, 0.2, vivid(mean(menu, *p)))).collect();
    let orbs = out.len() as u32;
    out.push(tile([0.0, 0.0, w, h], 0.0, [1.0; 3]));
    (out, orbs)
}

/// The colour a piece has on the whole.
fn mean(menu: &Menu, [l, t, r, b]: [f32; 4]) -> [f32; 3] {
    let [across, down] = [menu.px[0] as f32 / menu.at[2], menu.px[1] as f32 / menu.at[3]];
    let (mut sum, mut all) = ([0.0f32; 3], 0.0f32);
    for y in (t * down) as u32..((b * down) as u32).min(menu.px[1]) {
        for x in (l * across) as u32..((r * across) as u32).min(menu.px[0]) {
            let p = &menu.rgba[((y * menu.px[0] + x) * 4) as usize..][..3];
            (0..3).for_each(|k| sum[k] += f32::from(p[k]) / 255.0);
            all += 1.0;
        }
    }
    sum.map(|s| s / all.max(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The small menu is seen where the other effects have it, edge for edge.
    #[test]
    fn the_small_menu_stands_where_the_others_have_theirs() {
        let at = [44.0, 48.0, 224.0, 140.0];
        let menu = Menu { rgba: vec![200; 224 * 140 * 4], px: [224, 140], at, pieces: vec![[12.0, 38.0, 60.0, 80.0]] };
        let (tiles, orbs) = tiles(&menu);
        assert_eq!((orbs, tiles.len()), (1, 2));
        let e = eye([352, 216], at);
        let seen = |x: f32, y: f32| {
            let away = e.at[2] - MIDDLE[2];
            [((x - e.at[0]) / away - e.left) * e.per, 216.0 - ((y - e.at[1]) / away - e.low) * e.per]
        };
        let whole = tiles[1];
        let (a, b) = (seen(whole.at[0] - whole.wide, whole.at[1] + whole.high), seen(whole.at[0] + whole.wide, whole.at[1] - whole.high));
        for (is, should) in a.into_iter().chain(b).zip([44.0, 48.0, 268.0, 188.0]) {
            assert!((is - should).abs() < 0.1, "{a:?} {b:?}");
        }
    }
}
