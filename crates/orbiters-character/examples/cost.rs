//! What a character costs the graphics card, pass by pass, and pictures of it to compare between two versions of this crate. No
//! window. The card stays busy the whole time and draws a fixed piece of work of the same size beside every character ("fixed"):
//! two runs are held against each other at the same clock.
//!
//! `cost --character <file|human|digitigrade> [--gpu integrated|graphics-card] [--acts a,b|all] [--tall 1000] [--page 1920x1280]
//! [--seconds 20] [--hand pulls] [--pictures <folder>]`; `WGPU_BACKEND` as elsewhere. Times are medians in milliseconds.
use anyhow::{Context as _, Result, ensure};
use orbiters_character::acts::{ACTS, Act, act};
use orbiters_character::extras::{Extras, Ready};
use orbiters_character::format::Character;
use orbiters_character::light::{Light, Surroundings};
use orbiters_character::made_up::{Build, character};
use orbiters_character::glam::Vec3;
use orbiters_character::player::Player;
use orbiters_character::touch::Spot;
use orbiters_character::stage::{Pipes, Shot, Stage};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

const MARKS: u32 = 32;
/// Frames on their way to the card at once: it never waits for this program.
const AHEAD: usize = 3;
const FIXED: &str = "
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0, 0.0, 1.0);
}
@fragment fn fs(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    var x = p.xy * 0.01;
    for (var i = 0; i < 1000; i++) { x = sin(x.yx * 1.3 + vec2<f32>(0.3, 0.7)); }
    return vec4<f32>(x, 0.0, 1.0);
}";

struct Asked {
    file: String,
    integrated: bool,
    acts: Vec<&'static Act>,
    tall: f32,
    page: [f32; 2],
    seconds: f32,
    pictures: Option<PathBuf>,
    hand: bool,
}

/// A hand takes one of its own, pulls it aside and lets go, once in every second and a half.
fn pulled(player: &mut Player, n: u32) {
    let hold = player.aim(Spot::HandR);
    match n {
        5 => player.press(hold),
        6..60 => player.drag(hold.at + Vec3::new(0.25, 0.1, 0.1) * player.rig.unit),
        60 => player.let_go(),
        _ => {}
    }
}

fn asked() -> Result<Asked> {
    let mut a = Asked { file: "human".into(), integrated: false, acts: vec![&ACTS[0]], tall: 1000.0, page: [1920.0, 1280.0], seconds: 20.0, pictures: None, hand: false };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let v = it.next().with_context(|| format!("{k} what?"))?;
        match k.as_str() {
            "--character" => a.file = v,
            "--gpu" => a.integrated = v == "integrated",
            "--acts" if v == "all" => a.acts = ACTS.iter().collect(),
            "--acts" => a.acts = v.split(',').map(|id| act(id).with_context(|| format!("no animation {id}"))).collect::<Result<_>>()?,
            "--tall" => a.tall = v.parse()?,
            "--page" => {
                let (w, h) = v.split_once('x').context("--page 1920x1280")?;
                a.page = [w.parse()?, h.parse()?];
            }
            "--seconds" => a.seconds = v.parse()?,
            "--hand" => a.hand = v == "pulls",
            "--pictures" => a.pictures = Some(v.into()),
            _ => anyhow::bail!("{k}?"),
        }
    }
    Ok(a)
}

/// A dark window with green light in it.
fn light() -> Light {
    let (w, h) = (48usize, 30usize);
    let pixels = (0..w * h)
        .map(|i| ((i % w) as f32 / w as f32, (i / w) as f32 / h as f32))
        .map(|(x, y)| {
            let band = (-((x - 0.25 - y * 0.35) * 7.0).powi(2)).exp() + (-((x - 0.75 - y * 0.2) * 8.0).powi(2)).exp();
            [(7.0 + 6.0 * band) as u8, (11.0 + 52.0 * band) as u8, (11.0 + 26.0 * band) as u8, 255]
        })
        .collect();
    Surroundings { width: w, height: h, pixels }.light([0.3, 0.7], 0.1, 0.9)
}

fn play(player: &mut Player, pipes: &Pipes, d: &wgpu::Device, a: &'static Act) {
    pipes.ready_for(d, a);
    player.play_ready(a, Ready::new(a, &Extras::default()));
}

fn main() -> Result<()> {
    let asked = asked()?;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::from_env().unwrap_or(if cfg!(windows) { wgpu::Backends::DX12 } else { wgpu::Backends::PRIMARY }),
        flags: wgpu::InstanceFlags::empty(),
        backend_options: wgpu::BackendOptions::default(),
        memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
        display: None,
    });
    let kind = if asked.integrated { wgpu::DeviceType::IntegratedGpu } else { wgpu::DeviceType::DiscreteGpu };
    let all = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
    let adapter = all.into_iter().find(|a| a.get_info().device_type == kind).context("no such graphics card")?;
    let timing = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
    let desc = wgpu::DeviceDescriptor { required_features: timing, required_limits: adapter.limits(), ..Default::default() };
    let (d, q) = pollster::block_on(adapter.request_device(&desc))?;
    let info = adapter.get_info();
    println!("card={} backend={:?}", info.name, info.backend);

    let c = match asked.file.as_str() {
        "human" => character(Build::HUMAN),
        "digitigrade" => character(Build::DIGITIGRADE),
        f => Character::read(&std::fs::read(f)?)?,
    };
    let pipes = Arc::new(Pipes::new(&d));
    let began = Instant::now();
    let (mut stage, mut player) = Stage::new(&d, &q, pipes.clone(), &c, &|| false)?.context("no stage")?;
    println!("made_ms={}", began.elapsed().as_millis());
    let light = light();
    let page = asked.page;
    let shot = Shot { page, x: page[0] * 0.5, floor: (page[1] + asked.tall) * 0.5, tall: asked.tall };
    if let Some(folder) = &asked.pictures {
        return pictures(&d, &q, &pipes, &mut stage, &mut player, &light, &shot, &asked.acts, folder);
    }

    let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(FIXED.into()) });
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let fixed = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(format.into())] }),
        multiview_mask: None,
        cache: None,
    });
    let side = 512;
    let onto = d
        .create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&Default::default());
    let marks = d.create_query_set(&wgpu::QuerySetDescriptor { label: None, ty: wgpu::QueryType::Timestamp, count: MARKS });
    let size = u64::from(MARKS) * 8;
    let buffer = |usage| d.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage, mapped_at_creation: false });
    let resolved = buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
    let mut free: Vec<wgpu::Buffer> = (0..AHEAD).map(|_| buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST)).collect();
    let mut waiting: VecDeque<(wgpu::SubmissionIndex, wgpu::Buffer, Vec<&'static str>)> = VecDeque::new();
    for a in &asked.acts {
        play(&mut player, &pipes, &d, a);
        player.seek(a.intro_len + 0.5);
        let mut took: BTreeMap<&'static str, Vec<f32>> = BTreeMap::new();
        let mut areas = BTreeMap::<[u32; 2], usize>::new();
        let mut moved: Vec<f32> = vec![];
        let began = Instant::now();
        let warm = (asked.seconds * 0.2).min(3.0);
        let mut n = 0;
        while began.elapsed().as_secs_f32() < asked.seconds {
            // The same moments whatever the speed: a second and a half of its idle again and again.
            let moment = Instant::now();
            if asked.hand {
                pulled(&mut player, n % 90);
            }
            player.advance(1.0 / 60.0);
            moved.push(moment.elapsed().as_secs_f32() * 1000.0);
            n += 1;
            if n % 90 == 0 {
                player.seek(a.intro_len + 0.5);
            }
            let mut enc = d.create_command_encoder(&Default::default());
            let mut names: Vec<&'static str> = vec!["fixed"];
            enc.write_timestamp(&marks, 0);
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &onto, depth_slice: None, resolve_target: None, ops: wgpu::Operations::default() })],
                    ..Default::default()
                });
                pass.set_pipeline(&fixed);
                pass.draw(0..3, 0..1);
            }
            let area = stage.draw_marked(&d, &q, &mut enc, &player, &light, &shot, |enc, name| {
                enc.write_timestamp(&marks, names.len() as u32);
                names.push(name);
            });
            let area = area.context("nothing drawn")?;
            *areas.entry([area.width, area.height]).or_default() += 1;
            let count = names.len() as u32;
            ensure!(count <= MARKS, "too many passes");
            let read = free.pop().context("a buffer")?;
            enc.resolve_query_set(&marks, 0..count, &resolved, 0);
            enc.copy_buffer_to_buffer(&resolved, 0, &read, 0, u64::from(count) * 8);
            let sent = q.submit([enc.finish()]);
            read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
            waiting.push_back((sent, read, names));
            while free.is_empty() || (waiting.len() > 0 && began.elapsed().as_secs_f32() >= asked.seconds) {
                let Some((sent, read, names)) = waiting.pop_front() else { break };
                d.poll(wgpu::PollType::Wait { submission_index: Some(sent), timeout: None })?;
                {
                    let data = read.slice(..).get_mapped_range()?;
                    let ticks: Vec<u64> = data.chunks_exact(8).take(names.len()).map(bytemuck::pod_read_unaligned).collect();
                    if began.elapsed().as_secs_f32() > warm && ticks.is_sorted() {
                        let ms = |a: u64, b: u64| ((b - a) as f64 * f64::from(q.get_timestamp_period()) / 1e6) as f32;
                        let mut frame: BTreeMap<&'static str, f32> = BTreeMap::new();
                        for (t, name) in ticks.windows(2).zip(&names) {
                            *frame.entry(name).or_default() += ms(t[0], t[1]);
                        }
                        frame.insert("all", ms(ticks[1], ticks[ticks.len() - 1]));
                        frame.into_iter().for_each(|(k, v)| took.entry(k).or_default().push(v));
                    }
                }
                read.unmap();
                free.push(read);
            }
        }
        let mut line = format!("act={} frames={}", a.id, took.get("all").map_or(0, Vec::len));
        for (k, v) in &mut took {
            v.sort_by(f32::total_cmp);
            line += &format!(" {k}={:.4}", v[v.len() / 2]);
        }
        moved.sort_by(f32::total_cmp);
        println!("{line} processor={:.4} processor_worst={:.4} sizes={areas:?}", moved[moved.len() / 2], moved[moved.len() * 99 / 100]);
    }
    let mb = d.generate_allocator_report().map_or(0.0, |r| r.total_allocated_bytes as f64 / 1e6);
    println!("allocated_mb={mb:.2}");
    Ok(())
}

/// Moments of each animation, frames one after another, and the body half gone and half clear.
#[allow(clippy::too_many_arguments)]
fn pictures(d: &wgpu::Device, q: &wgpu::Queue, pipes: &Pipes, stage: &mut Stage, player: &mut Player, light: &Light, shot: &Shot, acts: &[&'static Act], folder: &std::path::Path) -> Result<()> {
    std::fs::create_dir_all(folder)?;
    let [w, h] = shot.page.map(|s| s as u32);
    let save = |stage: &mut Stage, player: &Player, name: String| -> Result<()> {
        let pixels = stage.taken(d, q, player, light, shot).context("no picture")?;
        image::save_buffer(folder.join(name + ".png"), &pixels, w, h, image::ExtendedColorType::Rgba8)?;
        Ok(())
    };
    for a in acts {
        play(player, pipes, d, a);
        for k in 0..6 {
            player.seek(a.intro_len * (k as f32 + 0.5) / 6.0);
            save(stage, player, format!("{}-intro{k}", a.id))?;
        }
        for k in 0..3 {
            player.seek(a.intro_len + a.idle_len * (k as f32 + 0.3) / 3.0);
            save(stage, player, format!("{}-idle{k}", a.id))?;
        }
        player.seek(a.intro_len * 0.6);
        for k in 0..6 {
            player.advance(1.0 / 60.0);
            save(stage, player, format!("{}-next{k}", a.id))?;
        }
    }
    play(player, pipes, d, acts[0]);
    player.seek(acts[0].intro_len + 0.5);
    let whole = player.frame.skin.clone();
    for (k, (gone, way, opacity)) in [(0.05, 0.0, 1.0), (0.5, 0.0, 1.0), (0.5, 1.0, 1.0), (0.6, -1.0, 1.0), (0.97, 0.0, 1.0), (0.0, 0.0, 0.6), (0.0, 0.0, 0.2), (0.4, 0.0, 0.7)].into_iter().enumerate() {
        (player.frame.skin.dissolve, player.frame.skin.dissolve_way, player.frame.skin.opacity) = (gone, way, opacity);
        save(stage, player, format!("skin-{k}"))?;
    }
    player.frame.skin = whole;
    Ok(())
}
