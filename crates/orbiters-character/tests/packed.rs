//! An avatar that was packed and opened again, drawn beside the one it was made of. With `ORBITERS_CHARACTER_PICTURES` naming a folder the
//! three are left there to look at: the source, the first moment, the sharp one.
use orbiters_character::acts::ACTS;
use orbiters_character::format::*;
use orbiters_character::light::Light;
use orbiters_character::made_up::{Build, character};
use orbiters_character::packed;
use orbiters_character::stage::{Pipes, Shot, Stage};
use std::sync::Arc;

const SIZE: [u32; 2] = [600, 800];

fn png(side: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let mut out = vec![];
    image::RgbaImage::from_fn(side, side, |x, y| image::Rgba(f(x, y))).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    out
}

/// Cloth with threads, hair with holes in it, and bumps.
fn painted() -> Character {
    let mut c = character(Build { fine: 2, ..Build::DIGITIGRADE });
    c.avatar_id = "avtr_made-up".into();
    let wave = |x: u32, y: u32, k: f32| ((x as f32 * k).sin() * (y as f32 * k * 0.7).cos() * 0.5 + 0.5) * 60.0;
    let of = |data, linear| Picture { width: 1024, height: 1024, linear, data };
    c.pictures = vec![
        of(png(1024, |x, y| [120 + wave(x, y, 0.05) as u8, 70 + wave(y, x, 0.11) as u8, 60, 255]), false),
        of(png(1024, |x, y| if (x / 6 + y / 90) % 3 == 0 { [255, 0, 255, 0] } else { [90 + wave(x, y, 0.03) as u8, 60, 45, 255] }), false),
        of(png(1024, |x, y| [98 + wave(x, y, 0.2) as u8, 98 + wave(y, x, 0.2) as u8, 250, 255]), true),
    ];
    let m = &mut c.materials;
    (m[0].picture, m[0].normal_picture, m[1].picture) = (Some(0), Some(2), Some(0));
    (m[4].picture, m[4].alpha, m[4].cull) = (Some(1), Alpha::Cutout, Cull::Off);
    let body = &mut c.meshes[0];
    body.tangents = body.normals.iter().map(|n| n.any_orthonormal_vector().extend(1.0)).collect();
    c
}

#[test]
fn it_is_drawn_as_the_one_it_was_made_of() {
    let backends = if cfg!(windows) {
        wgpu::Backends::DX12
    } else if cfg!(target_os = "macos") {
        wgpu::Backends::METAL
    } else {
        wgpu::Backends::VULKAN
    };
    let i = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends,
        flags: wgpu::InstanceFlags::default().with_env(),
        backend_options: wgpu::BackendOptions::default(),
        memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
        display: None,
    });
    // (Some of the machines these tests run on have no graphics card.)
    let Ok(a) =
        pollster::block_on(i.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() }))
    else {
        return;
    };
    let (d, q) = pollster::block_on(a.request_device(&wgpu::DeviceDescriptor { required_limits: a.limits(), ..Default::default() })).unwrap();
    let pipes = Arc::new(Pipes::new(&d));
    let draw = |c: &Character| {
        let (mut stage, mut player) = Stage::new(&d, &q, pipes.clone(), c, &|| false).unwrap().unwrap();
        pipes.ready_for(&d, &ACTS[0]);
        player.play(&ACTS[0]);
        player.seek(ACTS[0].intro_len + 2.0);
        let shot = Shot { page: SIZE.map(|s| s as f32), x: SIZE[0] as f32 / 2.0, floor: SIZE[1] as f32 - 40.0, tall: 700.0 };
        stage.taken(&d, &q, &player, &Light::default(), &shot).unwrap()
    };
    let c = painted();
    let (list, parts) = packed::pack(&c, &|| false).unwrap();
    let source = draw(&c);
    let first = draw(&packed::open(&list, &|i| (i < 2).then(|| parts[i].clone()), &|| false).unwrap());
    let sharp = draw(&packed::open(&list, &|i| Some(parts[i].clone()), &|| false).unwrap());
    if let Some(f) = std::env::var_os("ORBITERS_CHARACTER_PICTURES").map(std::path::PathBuf::from) {
        for (name, p) in [("source", &source), ("first", &first), ("sharp", &sharp)] {
            image::save_buffer(f.join(format!("packed-{name}.png")), p, SIZE[0], SIZE[1], image::ExtendedColorType::Rgba8).unwrap();
        }
    }
    let there = source.chunks_exact(4).filter(|p| p[3] > 200).count();
    assert!(there > 40_000, "{there} pixels of it");
    // Mean over what is there, and how many pixels anybody could tell apart.
    let off = |b: &[u8]| {
        let each = source.chunks_exact(4).zip(b.chunks_exact(4)).map(|(a, b)| (0..4).map(|k| a[k].abs_diff(b[k])).max().unwrap_or(0));
        let (sum, far) = each.fold((0f64, 0), |(s, n), e| (s + f64::from(e), n + usize::from(e > 24)));
        (sum / there as f64, far as f64 / there as f64)
    };
    let (first, sharp) = (off(&first), off(&sharp));
    eprintln!("first {first:?}, sharp {sharp:?}");
    // (Its tail, which hangs beside it, is the darkest and the most of this: ten in its red.)
    assert!(sharp.0 < 2.0 && sharp.1 < 0.005, "sharp: {sharp:?}");
    assert!(first.0 < 8.0 && sharp.0 < first.0, "first: {first:?}");
}
