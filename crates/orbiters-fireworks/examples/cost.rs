//! What the fireworks cost a graphics card, moment by moment, and whether they look as they did. No window, no headset.
//!
//! `cargo run --release -p orbiters-fireworks --example cost -- [--only <part of a name>] [--save <folder>] [--against <folder>]`
//!
//! Each moment is drawn several times in one go and waited for; the median of a few such goes counts. `--save` keeps the pictures as raw values, `--against`
//! says how far today's are from those.
use orbiters_fireworks::{shown, vivid, Engine, Eye, Kind, Moment, Targets, Tile, Variant};
use std::future::Future;
use std::path::PathBuf;
use std::time::Instant;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Draws in one go, and goes.
const DRAWS: u32 = 4;
const GOES: usize = 5;
const SEED: u32 = 77;
const EYE: [f32; 3] = [0.0, 1.6, 0.0];

fn wait<T>(f: impl Future<Output = T>) -> T {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}

/// A menu of six by four tiles, 60 cm before the person.
fn menu() -> Vec<Tile> {
    let tile = |x: f32, y: f32, wide: f32, high: f32, color: [f32; 3], uv: [f32; 4]| Tile { at: [x, 1.55 + y, -0.6], wide, right: [1.0, 0.0, 0.0], high, up: [0.0, 1.0, 0.0], round: 0.006, color: vivid(color), look: 1.0, uv };
    let mut all: Vec<Tile> = (0..24)
        .map(|k| {
            let (c, r) = ((k % 6) as f32, (k / 6) as f32);
            let color = [[0.1, 0.8, 0.4], [0.5, 0.3, 0.9], [0.2, 0.5, 0.9], [0.9, 0.6, 0.2]][k % 4];
            tile((c - 2.5) * 0.075, (1.5 - r) * 0.075, 0.034, 0.034, color, [c / 6.0, r / 4.0, 1.0 / 6.0, 0.25])
        })
        .collect();
    all.push(tile(0.0, 0.0, 0.235, 0.16, [1.0; 3], [0.0, 0.0, 1.0, 1.0]));
    all
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let (only, save, against) = (after("--only").unwrap_or_default(), after("--save").map(PathBuf::from), after("--against").map(PathBuf::from));
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = wait(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() })).expect("a graphics card");
    let (device, queue) = wait(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: adapter.limits(), ..Default::default() })).expect("a device");
    println!("{} ({:?})", adapter.get_info().name, adapter.get_info().backend);
    let engine = Engine::new(&device, &queue, &[(FORMAT, 1)]);
    let texture = |w: u32, h: u32, format, usage| {
        device.create_texture(&wgpu::TextureDescriptor { label: None, size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[] })
    };
    let picture = texture(1024, 1024, wgpu::TextureFormat::Rgba8UnormSrgb, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
    let pixels: Vec<u8> = (0..1024u32 * 1024).flat_map(|i| [(i % 1024 / 4) as u8, (i / 1024 / 4) as u8, 120, 255]).collect();
    queue.write_texture(picture.as_image_copy(), &pixels, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4096), rows_per_image: None }, picture.size());
    let picture = picture.create_view(&Default::default());
    let tiles = menu();
    println!("{:<22}{:>7}{:>9}{:>9}{:>9}{:>9}{:>9}{:>8}", "", "moment", "sparks", "ms", "", "", "", "");

    for v in shown::closings().iter().chain(shown::backgrounds()).filter(|v| v.id.contains(&only)) {
        let began = Instant::now();
        let show = engine.make(v).expect("its programs");
        let made = began.elapsed().as_millis();
        let (size, eyes, moments) = staged(v);
        let to = texture(size[0], size[1], FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let view = to.create_view(&Default::default());
        let row = (size[0] * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let read = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(row * size[1]), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let counts = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 32, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut targets = Targets::default();
        let (mut all, mut cpu, mut worst_off, mut off) = (Vec::new(), Vec::new(), 0u8, 0.0f64);
        for (n, t) in moments.iter().enumerate() {
            let m = Moment { wash: if v.kind == Kind::Background { 0.5 } else { 0.0 }, calm: if v.kind == Kind::Background { 0.3 } else { 0.0 }, ..Moment::plain(*t, SEED, EYE) };
            let mut took = Vec::new();
            for _ in 0..GOES {
                let mut enc = device.create_command_encoder(&Default::default());
                let began = Instant::now();
                for _ in 0..DRAWS {
                    engine.draw(&mut enc, &show, &mut targets, &m, if v.kind == Kind::Closing { &tiles } else { &[] }, 24, Some(&picture), &eyes, &view, size);
                }
                cpu.push(began.elapsed().as_secs_f64() * 1e3 / f64::from(DRAWS));
                let commands = enc.finish();
                let began = Instant::now();
                queue.submit([commands]);
                device.poll(wgpu::PollType::wait_indefinitely()).expect("the card");
                took.push(began.elapsed().as_secs_f64() * 1e3 / f64::from(DRAWS));
            }
            took.sort_by(f64::total_cmp);
            let ms = took[GOES / 2];
            let mut enc = device.create_command_encoder(&Default::default());
            enc.copy_buffer_to_buffer(show.worked_out()[1], 0, &counts, 0, 32);
            enc.copy_texture_to_buffer(to.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &read, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } }, to.size());
            queue.submit([enc.finish()]);
            let take = |b: &wgpu::Buffer| {
                b.map_async(wgpu::MapMode::Read, .., |_| {});
                device.poll(wgpu::PollType::wait_indefinitely()).expect("the card");
                let bytes = b.get_mapped_range(..).expect("its memory").to_vec();
                b.unmap();
                bytes
            };
            let sparks = u32::from_le_bytes(take(&counts)[4..8].try_into().expect("four bytes"));
            if save.is_some() || against.is_some() {
                let now = take(&read);
                let name = format!("{}-{n:03}.raw", v.id);
                if let Some(folder) = &save {
                    std::fs::create_dir_all(folder).expect("a folder");
                    std::fs::write(folder.join(&name), &now).expect("a file");
                }
                if let Some(before) = against.as_ref().and_then(|f| std::fs::read(f.join(&name)).ok()) {
                    let apart = now.iter().zip(&before).map(|(a, b)| a.abs_diff(*b));
                    worst_off = worst_off.max(apart.clone().max().unwrap_or(0));
                    off += apart.map(f64::from).sum::<f64>() / now.len() as f64 / moments.len() as f64;
                }
            }
            println!("{:<22}{t:>7.2}{sparks:>9}{ms:>9.2}", v.id);
            all.push(ms);
        }
        cpu.sort_by(f64::total_cmp);
        let mean = all.iter().sum::<f64>() / all.len() as f64;
        all.sort_by(f64::total_cmp);
        println!("= {:<20} mean {mean:.2} ms, least {:.2}, most {:.2}; recording {:.3} ms; made in {made} ms{}", v.id, all[0], all[all.len() - 1], cpu[cpu.len() / 2], if against.is_some() { format!("; apart {off:.4} on average, {worst_off} of 255 at most") } else { String::new() });
    }
}

/// The target, the eyes in it and the moments: both eyes of a usual headset for a menu, a large window for a background.
fn staged(v: &Variant) -> ([u32; 2], Vec<Eye>, Vec<f32>) {
    if v.kind == Kind::Background {
        let size = [2560, 1440];
        // (Three of its passages: each has another high point.)
        return (size, vec![Eye::window(size)], (0..72).map(|k| 0.6 + k as f32 * 1.5).collect());
    }
    let one = [1600, 1728];
    let eyes = [-0.032f32, 0.032].iter().enumerate().map(|(n, x)| Eye { rect: [n as u32 * one[0], 0, one[0], one[1]], ..Eye::plain(one, [*x, EYE[1], 0.0], 0.0, 0.0, 97.0) }).collect();
    ([2 * one[0], one[1]], eyes, (0..24).map(|k| 0.06 + k as f32 * 0.125).collect())
}
