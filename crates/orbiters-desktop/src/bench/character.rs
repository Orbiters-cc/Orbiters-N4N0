//! --gpu-bench frametime --character <file|made-up> --size 1920x1280 --warmup 120 --frames 240
//! [--act <id>] [--moving-background] [--captures <folder>] [--gpu integrated|graphics-card].
//! A fixed-height actor over the real offline Home page. Deliberately independent of the window's
//! repaint policy. `--bend <corners>`: a blend shape of so many corners is moved in every second quarter of the frames, as by a hand that
//! drags its slider; the others are at rest before, between and after. CSV in milliseconds. Captures are premultiplied RGBA and outside the timed run.
use super::{App, Controller, Ctl, Drawing, Local, Page, Settings};
use anyhow::Context as _;
use eframe::wgpu;
use egui::{Color32, Pos2, RawInput, Rect, ViewportId, pos2, vec2};
use orbiters_character::acts::{self, ACTS};
use orbiters_character::extras::{Extras, Ready};
use orbiters_character::format::{Alpha, Character};
use orbiters_character::light::Light;
use orbiters_character::made_up::{self, Build};
use orbiters_character::glam::Vec3;
use orbiters_character::stage::bend::{Bent, Moves};
use orbiters_character::stage::{Pipes, Shot, Stage};
use orbiters_core::appearance::Background;
use orbiters_ui::glass;
use std::{path::PathBuf, sync::Arc, time::Instant};

#[derive(Default)]
pub(super) struct Options {
    pub file: Option<String>,
    pub act: Option<String>,
    pub captures: Option<PathBuf>,
    pub moving: bool,
    pub bend: usize,
}

/// Something a shape of the avatar's largest mesh could do to `n` of its corners.
fn bent(stage: &Stage, c: &Character, d: &wgpu::Device, q: &wgpu::Queue, n: usize) -> anyhow::Result<Bent> {
    let k = (0..c.meshes.len()).max_by_key(|k| c.meshes[*k].positions.len()).context("no mesh")?;
    let m = &c.meshes[k];
    let n = n.min(m.positions.len());
    println!("bends {n} of the {} corners of a mesh", m.positions.len());
    let moves: Vec<_> = (0..n).map(|i| Moves { corner: i as u32, at: m.positions[i], normal: m.normals[i], by: m.normals[i] * 0.01, turn: Vec3::ZERO }).collect();
    let t = Instant::now();
    let bent = stage.bendable().context("this graphics card bends nothing")?.bent(d, q, k, m, &moves).map_err(|no| anyhow::Error::msg(no.why()))?;
    println!("made_ms={:.3}", t.elapsed().as_secs_f64() * 1e3);
    Ok(bent)
}

pub(super) fn run(draw: &Drawing, options: &Options, file: &str, warmup: usize, frames: usize) -> anyhow::Result<()> {
    anyhow::ensure!(draw.marks.is_some(), "GPU encoder timestamps unavailable");
    anyhow::ensure!(frames > 0 && warmup.checked_add(frames).is_some(), "invalid frame count");
    let [w, h] = draw.desc.size_in_pixels;
    let page = [w as f32, h as f32];
    let tall = (page[1] * 0.8).min(1000.0);
    let shot = Shot { page, x: page[0] * 0.5, floor: (page[1] + tall) * 0.5, tall };
    let act = match &options.act {
        Some(id) => acts::act(id).context("unknown animation")?,
        None => &ACTS[0],
    };
    let c = if file == "made-up" { made_up::character(Build::HUMAN) } else { Character::read(&std::fs::read(file)?)? };
    let mut counts = [0usize; 3];
    let (mut vertices, mut bones, mut draws) = (0, 0, 0);
    for m in &c.meshes {
        if m.positions.is_empty() || m.skin_bones.is_empty() || bones + m.skin_bones.len() > usize::from(u16::MAX) {
            continue;
        }
        vertices += m.positions.len();
        bones += m.skin_bones.len();
        for piece in m.submeshes.iter().filter(|piece| piece.count >= 3) {
            draws += 1;
            let index = match c.materials[piece.material].alpha {
                Alpha::Opaque => 0,
                Alpha::Cutout => 1,
                _ => 2,
            };
            counts[index] += piece.count as usize / 3;
        }
    }
    let triangles = counts.iter().sum::<usize>();
    let (d, q) = (&draw.device, &draw.queue);
    let pipes = Arc::new(Pipes::new(d));
    let (mut stage, mut player) = Stage::new(d, q, pipes.clone(), &c, &|| false)?.context("no stage")?;
    pipes.ready_for(d, act);
    player.play_ready(act, Ready::new(act, &Extras::default()));
    player.seek(act.intro_len + 0.5);
    let light = Light::default();
    println!("vertices={vertices} triangles={triangles} height={tall} act={} period_ns={}", act.id, q.get_timestamp_period());

    println!("pieces={draws} opaque={} cutout={} blended={} bones={bones}", counts[0], counts[1], counts[2]);
    let mut settings = Settings::default();
    settings.appearance.background = if options.moving { Background::AeroShards2 } else { Background::None };
    settings.appearance.animate = options.moving;
    (settings.usage, settings.diagnostics) = (orbiters_core::settings::UsageSettings::answer(true), orbiters_core::settings::DiagnosticsSettings::answer(true));
    let ctl = Controller::new(settings.clone());
    ctl.set_snapshot(crate::screenshot::b1233_groups_3d::signed_in(&crate::screenshot::idle_snapshot(&settings, &[])));
    let backend: Ctl = Arc::new(Local::new(ctl));
    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    let mut app = App::offline(backend);
    app.set_gpu(draw.handles());
    app.set_page(Page::Home, 0.0);
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(page[0], page[1]));
    let mut shown: Option<(egui::TextureId, wgpu::Texture)> = None;
    const COUNT: u32 = 32;
    let marks = d.create_query_set(&wgpu::QuerySetDescriptor { label: None, ty: wgpu::QueryType::Timestamp, count: COUNT });
    let buffer = |usage| d.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(COUNT) * 8, usage, mapped_at_creation: false });
    let resolved = buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
    let read = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
    let bent = (options.bend > 0).then(|| bent(&stage, &c, d, q, options.bend)).transpose()?;
    println!("frame,width,height,avatar,before_window,window,passes_in_order_ms");
    for i in 0..warmup + frames {
        player.advance(1.0 / 60.0);
        let moves = i >= warmup && (i - warmup) * 4 / frames % 2 == 1;
        let mut bend = [0.0; 2];
        if let Some(b) = bent.as_ref().filter(|_| moves) {
            let mark = |k: u32, end: bool| {
                let mut enc = d.create_command_encoder(&Default::default());
                enc.write_timestamp(&marks, k);
                if end {
                    enc.resolve_query_set(&marks, k - 1..k + 1, &resolved, 0);
                    enc.copy_buffer_to_buffer(&resolved, 0, &read, 0, 16);
                }
                q.submit([enc.finish()]);
            };
            mark(COUNT - 2, false);
            let t = Instant::now();
            anyhow::ensure!(b.to(d, q, (i as f32 * 0.1).sin() * 0.5 + 0.5), "it bends no more");
            bend[0] = t.elapsed().as_secs_f64() * 1e3;
            mark(COUNT - 1, true);
            read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
            d.poll(wgpu::PollType::wait_indefinitely()).context("GPU poll")?;
            let t: [u64; 2] = bytemuck::pod_read_unaligned(&read.slice(..16).get_mapped_range()?[..]);
            read.unmap();
            bend[1] = t[1].saturating_sub(t[0]) as f64 * f64::from(q.get_timestamp_period()) / 1e6;
        }
        let mut enc = d.create_command_encoder(&Default::default());
        let mut names = Vec::with_capacity(COUNT as usize);
        let area = stage
            .draw_marked(d, q, &mut enc, &player, &light, &shot, |enc, name| {
                enc.write_timestamp(&marks, names.len() as u32);
                names.push(name);
            })
            .context("empty picture")?;
        let n = names.len() as u32;
        enc.resolve_query_set(&marks, 0..n, &resolved, 0);
        enc.copy_buffer_to_buffer(&resolved, 0, &read, 0, u64::from(n) * 8);
        q.submit([enc.finish()]);
        read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let (view, _) = stage.picture().context("missing view")?;
        let texture = stage.picture_texture().context("missing texture")?;
        let (id, known) = shown.get_or_insert_with(|| (draw.renderer.write().register_native_texture(d, view, wgpu::FilterMode::Linear), texture.clone()));
        if known != texture {
            draw.renderer.write().update_egui_texture_from_wgpu_texture(d, view, wgpu::FilterMode::Linear, *id);
            *known = texture.clone();
        }
        let mut raw = RawInput { screen_rect: Some(screen), time: Some(i as f64 / 60.0), focused: true, ..Default::default() };
        raw.viewports.entry(ViewportId::ROOT).or_default().focused = Some(true);
        app.logic_offline(&ctx);
        let full = ctx.run_ui(raw, |ui| {
            app.draw(ui);
            let rect = Rect::from_min_size(pos2(area.x as f32, area.y as f32), vec2(area.width as f32, area.height as f32));
            ui.painter().image(*id, rect, Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)), Color32::WHITE);
        });
        let copies = glass::made(&draw.renderer);
        let (_, before, window) = draw.timed(&ctx, full, [w, h], 1.0)?;
        let ticks: Vec<u64> = read.slice(..).get_mapped_range()?.chunks_exact(8).take(n as usize).map(bytemuck::pod_read_unaligned).collect();
        read.unmap();
        if i >= warmup {
            // These are a breakdown of the pre-window work, never add them to the total.
            let [copy, blur] = if copies != glass::made(&draw.renderer) { glass::took(&draw.renderer).unwrap_or_default() } else { [0.0; 2] };
            let ms = |a: u64, b: u64| (b - a) as f64 * f64::from(q.get_timestamp_period()) / 1e6;
            anyhow::ensure!(ticks.is_sorted(), "nonmonotonic GPU clock");
            let passes = ticks.windows(2).zip(names).map(|(t, name)| format!("{name}={:.6}", ms(t[0], t[1]))).collect::<Vec<_>>().join(",");
            println!(
                "{},{},{},{:.6},{before:.6},{window:.6},{passes},copy={copy:.6},blur={blur:.6},bend_cpu={:.6},bend={:.6}",
                i - warmup,
                area.width,
                area.height,
                ms(ticks[0], ticks[ticks.len() - 1]),
                bend[0],
                bend[1]
            );
        }
    }
    println!("allocated_mb={:.2}", draw.allocated());
    if let Some(dir) = &options.captures {
        std::fs::create_dir_all(dir)?;
        for i in 0..8 {
            player.advance(1.0 / 60.0);
            let pixels = stage.taken(d, q, &player, &light, &shot).context("could not read picture")?;
            let path = dir.join(format!("frame-{i}.png"));
            anyhow::ensure!(!path.exists(), "capture already exists");
            image::save_buffer(path, &pixels, w, h, image::ExtendedColorType::Rgba8)?;
        }
    }
    Ok(())
}
