//! Kernel timings on a trained result: steps over a session's keyframes (or depth frames) as the worker prepares it,
//! every pass timed. The learning rates are tiny but not zero (Adam skips a slot whose rate is zero, which would hide
//! its cost), so the parameters stay as they are.
//!
//! ```text
//! cargo run --release --example kbench -- <session> [--ply <splats.ply>] [--steps N] [--width N] [--depth]
//!     [--stride N] [--sums float|fixed|cas] [--nested-forward] [--rounds]
//! ```
//! `--rounds` times what training does between its steps instead of the steps (a fading round, what the keyframes saw of
//! each Gaussian, the scores of eight views, the sky map's fill), three times each, with a checksum of what each gave: two
//! builds that print the same checksums decide the same.
//! `--stride N` times colour steps on every N-th pixel each way (crate::train::Settings::stride), at phase 0.
//! Prints milliseconds per step per section and a gradient checksum of one fixed step (the gradient sums must agree).

use anyhow::Context as _;
use orbiters_reconstruct::gpu::{DeviceOptions, Gpu, GradientSums, LearningRates, Target};
use orbiters_reconstruct::{ply, prepare, train};
use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    let mut it = std::env::args().skip(1);
    let (mut session, mut ply_path, mut steps, mut width, mut depth_steps, mut sums) = (None, None, 40usize, 1920u32, false, None);
    let mut stride = 1u32;
    let (mut nested, mut rounds) = (false, false);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--ply" => ply_path = Some(PathBuf::from(it.next().context("--ply")?)),
            "--steps" => steps = it.next().context("--steps")?.parse()?,
            "--width" => width = it.next().context("--width")?.parse()?,
            "--depth" => depth_steps = true,
            "--nested-forward" => nested = true,
            "--rounds" => rounds = true,
            "--stride" => stride = it.next().context("--stride")?.parse()?,
            "--sums" => {
                sums = Some(match it.next().context("--sums")?.as_str() {
                    "float" => GradientSums::Float,
                    "fixed" => GradientSums::FixedPoint,
                    "cas" => GradientSums::CompareAndSwap,
                    other => anyhow::bail!("--sums {other}: float, fixed or cas"),
                })
            }
            _ => session = Some(PathBuf::from(a)),
        }
    }
    let session = session.context("usage: kbench <session> [--ply p] [--steps n]")?;
    let prepared = prepare::prepare(&session, &prepare::Options { width, ..Default::default() }, |_| {})?;
    let data = &prepared.data;
    let g = ply::read(&ply_path.clone().unwrap_or_else(|| session.join("reconstruction").join("splats.ply")))?;
    let mut gpu = Gpu::with_options(DeviceOptions { sums, profile: !rounds, ..Default::default() })?;
    gpu.upload(&g);
    gpu.nested_forward = nested;
    // The sky map trained with the splats, when there is one: its passes are timed too.
    let sky_file = ply_path.as_ref().map_or_else(|| session.join("reconstruction"), |p| p.parent().map(PathBuf::from).unwrap_or_default()).join(orbiters_core::reconstruction::SKY_FILE);
    if sky_file.is_file() {
        let map = orbiters_reconstruct::sky::SkyMap::read(&sky_file)?;
        gpu.set_sky(Some((map.width, &map.rgb)))?;
        println!("with the sky map ({} across)", map.width);
    }
    gpu.set_mask(data.width, data.height, &data.mask)?;
    if rounds {
        return time_rounds(&mut gpu, data, &g);
    }
    let px = data.mask.iter().filter(|m| **m > 0.5).count() as f32;
    // Strided colour steps: every stride-th pixel from phase 0, the training resolution's footprint kept.
    let (sw, sh) = (data.width.div_ceil(stride), data.height.div_ceil(stride));
    let strided_mask: Vec<f32> = (0..sh).flat_map(|j| (0..sw).map(move |i| (j, i))).map(|(j, i)| data.mask[(stride * j * data.width + stride * i) as usize]).collect();
    let strided_px = strided_mask.iter().filter(|m| **m > 0.5).count() as f32;
    if stride > 1 {
        gpu.set_mask(sw, sh, &strided_mask)?;
    }
    let strided: Vec<(orbiters_reconstruct::camera::Camera, Vec<u32>)> = if stride > 1 {
        data.views
            .iter()
            .map(|v| {
                let c = &v.camera;
                let f = stride as f32;
                let cam = orbiters_reconstruct::camera::Camera { r: c.r, t: c.t, fx: c.fx / f, fy: c.fy / f, cx: c.cx / f, cy: c.cy / f, width: sw, height: sh };
                let img = (0..sh).flat_map(|j| (0..sw).map(move |i| (j, i))).map(|(j, i)| v.image[(stride * j * data.width + stride * i) as usize]).collect();
                (cam, img)
            })
            .collect()
    } else {
        Vec::new()
    };
    if stride > 1 {
        println!("strided colour steps: every {stride}th pixel, {sw}x{sh}");
    }
    let zero = LearningRates { means: 1e-20, log_scales: 1e-20, rotations: 1e-20, opacity: 1e-20, colors: 1e-20 };
    // Depth steps as training takes them: on the sample grid, trusted samples only.
    let depth: Vec<train::DepthTarget> = data.depth_views.iter().map(train::depth_target).collect();
    // Warm-up (pipelines, buffer growth), then timed steps.
    for k in 0..3 {
        let v = &data.views[k % data.views.len()];
        gpu.step(&v.camera, [0.0; 3], Target::Color { rgba: &v.image, scene_pixels: px, weight: 1.0, ssim: 0.2, robust: 0.0 }, Some(zero))?;
    }
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    gpu.profiler.as_ref().expect("timestamps").reset();
    let start = std::time::Instant::now();
    let mut entries = 0u64;
    for k in 0..steps {
        entries += if depth_steps && !depth.is_empty() {
            let t = &depth[k * 7 % depth.len()];
            let full = gpu.filter_2d;
            gpu.filter_2d = t.filter_2d;
            let stepped = gpu.step(&t.camera, [0.0; 3], Target::Depth { samples: &t.samples, weight: 0.3 }, Some(zero));
            gpu.filter_2d = full;
            stepped?
        } else if stride > 1 {
            let (cam, img) = &strided[k * 7 % strided.len()];
            let full = gpu.filter_2d;
            let f = (stride * stride) as f32;
            gpu.filter_2d = [full[0] / f, full[1] / f];
            let stepped = gpu.step(cam, [0.0; 3], Target::Color { rgba: img, scene_pixels: strided_px, weight: 1.0, ssim: 0.2, robust: 0.0 }, Some(zero));
            gpu.filter_2d = full;
            stepped?
        } else {
            let v = &data.views[k * 7 % data.views.len()];
            gpu.step(&v.camera, [0.0; 3], Target::Color { rgba: &v.image, scene_pixels: px, weight: 1.0, ssim: 0.2, robust: 0.0 }, Some(zero))?
        } as u64;
    }
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    let wall = start.elapsed().as_secs_f64() * 1000.0 / steps as f64;
    let p = gpu.profiler.as_ref().expect("timestamps");
    let (span, n) = p.span.get();
    println!("{}: {} splats, {}x{}, {:.0} entries/step, wall {wall:.2} ms/step (profiled), GPU span {:.2} ms", gpu.adapter, g.len(), data.width, data.height, entries as f64 / steps as f64, span / n.max(1) as f64);
    for (name, (ms, passes)) in p.totals.borrow().iter() {
        println!("  {name:<18} {:>8.3} ms  ({:.1} passes)", ms / n.max(1) as f64, *passes as f64 / n.max(1) as f64);
    }
    // Gradient checksum of one fixed colour step, taken without an Adam step: that is the step that writes the
    // gradients. With one (as this was) the buffer read here was never written, and every checksum printed was zero.
    let v = &data.views[1];
    gpu.step(&v.camera, [0.0; 3], Target::Color { rgba: &v.image, scene_pixels: px, weight: 1.0, ssim: 0.2, robust: 0.0 }, None)?;
    let grads = gpu.read_grads()?;
    let mut sums = [0f64; 5];
    for chunk in grads.chunks(16) {
        for (k, range) in [(0usize, 0..3usize), (1, 3..6), (2, 6..10), (3, 10..11), (4, 11..14)] {
            sums[k] += chunk[range].iter().map(|x| x.abs() as f64).sum::<f64>();
        }
    }
    println!("  grad |sum| means {:.6e} scales {:.6e} rot {:.6e} opacity {:.6e} colour {:.6e}", sums[0], sums[1], sums[2], sums[3], sums[4]);
    Ok(())
}

/// FNV-1a over the bits of what a round gave.
fn checksum(words: impl Iterator<Item = u32>) -> u64 {
    words.flat_map(u32::to_le_bytes).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// The rounds between the steps (`--rounds`): their time, and a checksum of what each decides.
fn time_rounds(gpu: &mut Gpu, data: &orbiters_reconstruct::dataset::Dataset, g: &orbiters_reconstruct::gaussians::Gaussians) -> anyhow::Result<()> {
    let cams: Vec<_> = data.views.iter().map(|v| v.camera).collect();
    let settings = train::Settings::default();
    let probe: Vec<usize> = (0..data.views.len()).step_by((data.views.len() / 8).max(1)).collect();
    println!("{} splats, {} views of {}x{}", g.len(), cams.len(), data.width, data.height);
    let timed = |name: &str, gpu: &mut Gpu, round: &mut dyn FnMut(&mut Gpu) -> anyhow::Result<u64>| -> anyhow::Result<()> {
        let mut line = format!("  {name:<8}");
        for _ in 0..3 {
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            let start = std::time::Instant::now();
            let sum = round(gpu)?;
            line += &format!(" {:>9.1} ms {sum:016x}", start.elapsed().as_secs_f64() * 1000.0);
        }
        println!("{line}");
        Ok(())
    };
    // Fading asks only which Gaussians reach the weight.
    timed("fade", gpu, &mut |gpu| Ok(checksum(gpu.visibility(&cams, settings.background, settings.unseen_weight)?.iter().map(|w| u32::from(*w >= settings.unseen_weight)))))?;
    timed("largest", gpu, &mut |gpu| Ok(checksum(gpu.visibility(&cams, settings.background, 0.0)?.iter().map(|w| w.to_bits()))))?;
    timed("seen", gpu, &mut |gpu| Ok(checksum(gpu.seen(&cams, settings.background)?.iter().flat_map(|s| [s.weight.to_bits(), s.views, u32::from(s.sectors), s.rate.to_bits()]))))?;
    timed("scores", gpu, &mut |gpu| Ok(checksum(train::evaluate(gpu, data, &probe, settings.background)?.iter().map(|p| p.to_bits()))))?;
    if let Some((width, rgb)) = gpu.sky()? {
        // The upper half known but for a hole, as a capture that never looked straight up or down leaves it.
        let (w, h) = (width as usize, width as usize / 2);
        let known: Vec<bool> = (0..w * h).map(|t| (h / 5..h * 3 / 5).contains(&(t / w)) && !(w / 3..w / 2).contains(&(t % w))).collect();
        timed("sky fill", gpu, &mut |_| {
            let mut map = orbiters_reconstruct::sky::SkyMap { width, rgb: rgb.clone() };
            map.fill(&known);
            Ok(checksum(map.rgb.iter().flatten().map(|v| v.to_bits())))
        })?;
    }
    Ok(())
}
