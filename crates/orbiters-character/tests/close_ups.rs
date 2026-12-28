//! For a developer's eyes: characters from files on this computer ([`Character::write`]'s) in chosen moments, from ahead and from
//! behind, close to the shoulders or whole, in the light of a dark window. Nothing without `ORBITERS_CHARACTER_FILES` (paths, `;`
//! between them) and `ORBITERS_CHARACTER_PICTURES` (a folder); `ORBITERS_CHARACTER_SHOTS` says the moments
//! (`headphones-on@8,arcane-summon@2.4`), `ORBITERS_CHARACTER_VIEW` how: `shoulders` (the default), `head`, `whole` or `film` (whole,
//! every 60 ms from that moment on).
use orbiters_character::acts::act;
use orbiters_character::extras::{Extras, Ready};
use orbiters_character::format::Character;
use orbiters_character::frame::Camera;
use orbiters_character::glam::Vec3;
use orbiters_character::light::Surroundings;
use orbiters_character::stage::{Pipes, Shot, Stage};
use std::sync::Arc;

const SIDE: u32 = 420;

/// A dark page with green light in it, about as the app's own background is.
fn window() -> Surroundings {
    let (w, h) = (48usize, 30usize);
    let pixels = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x as f32 / w as f32, y as f32 / h as f32)))
        .map(|(x, y)| {
            let band = (-((x - 0.25 - y * 0.35) * 7.0).powi(2)).exp() + (-((x - 0.75 - y * 0.2) * 8.0).powi(2)).exp();
            [(7.0 + 6.0 * band) as u8, (11.0 + 52.0 * band) as u8, (11.0 + 26.0 * band) as u8, 255]
        })
        .collect();
    Surroundings { width: w, height: h, pixels }
}

#[test]
fn characters_of_this_computer_in_chosen_moments() {
    let (Ok(files), Some(folder)) = (std::env::var("ORBITERS_CHARACTER_FILES"), std::env::var_os("ORBITERS_CHARACTER_PICTURES")) else { return };
    let shots = std::env::var("ORBITERS_CHARACTER_SHOTS").unwrap_or_else(|_| "headphones-on@8".into());
    let view = std::env::var("ORBITERS_CHARACTER_VIEW").unwrap_or_default();
    let shots: Vec<(&str, f32)> = shots.split(',').filter_map(|s| s.split_once('@')).map(|(a, t)| (a, t.parse().unwrap())).collect();
    let i = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: if cfg!(windows) { wgpu::Backends::DX12 } else { wgpu::Backends::PRIMARY },
        flags: wgpu::InstanceFlags::default().with_env(),
        backend_options: wgpu::BackendOptions::default(),
        memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
        display: None,
    });
    let a = pollster::block_on(i.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() })).unwrap();
    let (d, q) = pollster::block_on(a.request_device(&wgpu::DeviceDescriptor { required_limits: a.limits(), ..Default::default() })).unwrap();
    let pipes = Arc::new(Pipes::new(&d));
    let light = window().light([0.17, 0.34], 0.15, 0.93);
    let film = view == "film";
    let (high, tall) = if view == "whole" || film { (2.3, SIDE * 3 / 2) } else { (0.8, SIDE) };
    let cells = if film { 12 } else { shots.len() as u32 };
    let rows = if film { shots.len() as u32 } else { 2 };
    for file in files.split(';') {
        let mut c = Character::read(&std::fs::read(file).unwrap()).unwrap();
        let ours = c.n4n0_parts();
        println!("{} N4N0's own meshes left out", ours.len());
        c.leave_out(&ours);
        let (mut stage, mut player) = Stage::new(&d, &q, pipes.clone(), &c, &|| false).unwrap().unwrap();
        let b = player.rig.body;
        let mut sheet = vec![0u8; (SIDE * cells * tall * rows * 4) as usize];
        let mut put = |x: u32, y: u32, drawn: &[u8]| {
            for r in 0..tall {
                let to = (((y * tall + r) * SIDE * cells + x * SIDE) * 4) as usize;
                for (o, p) in sheet[to..][..(SIDE * 4) as usize].chunks_exact_mut(4).zip(drawn[(r * SIDE * 4) as usize..].chunks_exact(4)) {
                    let clear = 1.0 - f32::from(p[3]) / 255.0;
                    (0..3).for_each(|k| o[k] = (f32::from(p[k]) + [9.0, 14.0, 13.0][k] * clear).min(255.0) as u8);
                    o[3] = 255;
                }
            }
        };
        for (k, (id, t)) in shots.iter().enumerate() {
            let act = act(id).unwrap();
            pipes.ready_for(&d, act);
            player.play_ready(act, Ready::new(act, &Extras::default()));
            player.seek(*t);
            for n in 0..if film { 12 } else { 2u32 } {
                if film {
                    (0..4).for_each(|_| if n > 0 { player.advance(0.015) });
                } else if view != "whole" {
                    let at = if view == "head" { b.eyes - 0.05 } else { b.shoulders + 0.03 };
                    let hips = player.rig.part(&player.skel, orbiters_character::rig::Part::UpperChest).0 / player.rig.unit;
                    player.frame.camera = Camera { target: Vec3::new(hips.x, at, 0.0), yaw: 180.0 * n as f32, pitch: 6.0, height: high, ..Camera::default() };
                } else {
                    player.frame.camera = Camera { yaw: 180.0 * n as f32, ..Camera::default() };
                }
                let h = tall as f32;
                let shot = Shot { page: [SIDE as f32, h], x: SIDE as f32 * 0.5, floor: h * 0.905, tall: h * b.height / 2.3 };
                let drawn = stage.taken(&d, &q, &player, &light, &shot).unwrap();
                if film { put(n, k as u32, &drawn) } else { put(k as u32, n, &drawn) }
            }
        }
        let name = std::path::Path::new(file).file_stem().unwrap().to_string_lossy().into_owned();
        let view = if view.is_empty() { "shoulders" } else { &view };
        image::save_buffer(std::path::Path::new(&folder).join(format!("{view}-{name}.png")), &sheet, SIDE * cells, tall * rows, image::ExtendedColorType::Rgba8).unwrap();
    }
}
