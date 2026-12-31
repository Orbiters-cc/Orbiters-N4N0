//! `--world-bench <out> --waves <dir> --kept <folder> --listing <file>`: what the person sees while VRChat starts ([`super::show`]), without a
//! headset. The light copies are made of the pictures kept in `<folder>` (a copy of the cache's folder: it is written to) as the list in
//! `<file>` allows, then the night, and each of the first `--count` giving way to the next, are filmed as the left eye sees them, at
//! `--rate` frames a second: `<n>.png`. The label that names them ([`super::super::launch_label`], with made-up names) is written beside each as
//! `label-<n>.png` with how much of it shows in `label.csv`, its longest words in each language as `longest-<language>.png`, and where it and the starting card (`card.png`) stand in `label.json`. With `--calm`, as with reduced motion: no
//! wave, each fades to dark and the next one comes. `cost.csv`: what each frame's batch and the wave's own pass took on the graphics card.

use super::cache::Disk;
use super::light::{both, Light, Lights, Who};
use super::render::{self, FaceRenderer};
use super::show;
use super::shots;
use super::stereo::{self, Cube, Placement, PlayCamera};
use super::view::{self, Job, Quality, Work, CHANGE, MARGIN, WIDE_MARGIN};
use crate::overlay::launch_label::{OnFilm, Words, AWAY_M, WIDTH_M};
use eframe::wgpu;
use orbiters_openvr::Matrix34;
use orbiters_reconstruct::change_gpu::Wave;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

pub(super) fn film(device: &wgpu::Device, queue: &wgpu::Queue, start: &Matrix34, kept: &Path, listing: &Path, count: usize, rate: f32, calm: bool, vram: &dyn Fn() -> Option<u64>, out: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(out)?;
    let disk = Disk::new(kept.to_path_buf(), u64::MAX / 2, 0);
    let listed = super::catalog::parse(&std::fs::read_to_string(listing)?)?;
    let lights = Lights(&disk);
    let since = Instant::now();
    let made = lights.catch_up(&listed, &|| false);
    println!("{made} light copies made in {:.1} s", since.elapsed().as_secs_f32());
    let mut order: Vec<Arc<Light>> = vec![Arc::new(show::night(1))];
    for name in lights.names().iter().take(count) {
        let since = Instant::now();
        let Some(light) = lights.read(name) else { continue };
        println!("{name}: {} splats, read in {:.0} ms", light.gaussians.len(), since.elapsed().as_secs_f32() * 1e3);
        order.push(Arc::new(light));
    }
    let quality = Quality::Performance;
    let (tangents, views) = ([shots::LEFT_TANGENTS, shots::right_tangents()], shots::eye_views(start));
    let eyes = [stereo::position(&views[0]), stereo::position(&views[1])];
    let pixels = quality.pixels();
    let cube = Cube { center: stereo::scale(stereo::add(eyes[0], eyes[1]), 0.5), half: show::FAR_M, pixels, margin: MARGIN };
    let since = Instant::now();
    let mut renderer = FaceRenderer::new(device.clone(), queue.clone());
    let timed = renderer.time_batches();
    println!("renderer made in {:.0} ms", since.elapsed().as_secs_f32() * 1e3);
    let cameras = PlayCamera::wide_pair(&views, tangents, WIDE_MARGIN, quality.wide_per_tan(), 3072);
    renderer.wide_room((cameras[0].width.max(cameras[1].width), cameras[0].height.max(cameras[1].height)), pixels + 2 * MARGIN);
    let targets: Vec<wgpu::Texture> = (0..12).map(|_| render::face_texture(device, pixels + 2 * MARGIN)).collect();
    let refs: Vec<&wgpu::Texture> = targets.iter().collect();
    let (mut frame, mut cost) = (0, String::from("change,t,wall_ms,gpu_ms\n"));
    // Nobody's own world or name is on a film.
    let who = |author: Option<&str>, uploader: Option<&str>| Who { author: author.map(Into::into), uploader: uploader.map(Into::into) };
    let named = [("Sample Pines", who(Some("Mei"), Some("Kite"))), ("The Observatory at the End of the Very Long Pier", who(Some("Studio Sample"), Some("Juno"))), ("星見の丘と静かな海", who(None, Some("さくら")))].map(|(world, who)| Words { world: world.into(), who });
    let (mut label, began, mut shows) = (OnFilm::new(start), Instant::now(), String::from("frame,shows\n"));
    let (px, card) = label.starting();
    shots::write_png(&out.join("card.png"), px[0], px[1], &card)?;
    for (language, px, picture) in label.longest() {
        shots::write_png(&out.join(format!("longest-{language}.png")), px[0], px[1], &picture)?;
    }
    let stands = serde_json::json!({ "eye": views[0].m, "tangents": tangents[0], "label": { "at": label.label.m, "width": WIDTH_M }, "card": { "at": label.card.m, "width": crate::launching::VR_WIDTH_M } });
    std::fs::write(out.join("label.json"), stands.to_string())?;
    for (n, pair) in order.windows(2).enumerate() {
        let since = Instant::now();
        let capture = both(&pair[0], &pair[1]);
        let joined = since.elapsed();
        renderer.load(&capture)?;
        renderer.finish()?;
        println!("change {n}: {} splats, joined in {:.0} ms, on the graphics card in {:.0} ms, {:?} MB there", capture.gaussians.len(), joined.as_secs_f32() * 1e3, (since.elapsed() - joined).as_secs_f32() * 1e3, vram());
        let placement = Placement::at(&capture.view, start);
        let splats = capture.gaussians.len();
        let pace = capture.change.as_ref().map(|c| c.pace).ok_or_else(|| anyhow::anyhow!("no change in it"))?;
        let frames = (CHANGE.as_secs_f32() * rate).round() as usize;
        // A second of the picture that was, then the wave, then a second of the new one (as still as the head: one frame repeated).
        for i in (0..=frames).filter(|i| !calm || i % frames == 0) {
            let t = i as f32 / frames as f32;
            let mut whole = Vec::new();
            for round in 0..if i == 0 { 2 } else { 1 } {
                let work = if round == 0 && i == 0 { Work::Faces((0..6).map(|f| (f, 0)).collect()) } else { Work::Wide { cameras, faces: (0..6).filter(|&f| cameras.iter().any(|c| cube.face_in(f, c))).map(|f| (f, 0)).collect() } };
                let since = Instant::now();
                renderer.change(Some(&Wave::at(t, &pace, crate::overlay::launching::wave_light())));
                view::draw(&mut renderer, &Job { id: 0, cube, cube_index: 0, placement, eyes, work, count: splats, clip: None, opening: None }, &refs)?;
                let wall = since.elapsed().as_secs_f64() * 1e3;
                let gpu = if timed { renderer.take_times().map(|t| t.busy_ms) } else { None };
                if round > 0 || i > 0 {
                    cost += &format!("{n},{t:.3},{wall:.2},{:.2}\n", gpu.unwrap_or(-1.0));
                }
            }
            for f in 0..6 {
                whole.push(super::film::read_face(device, queue, &targets[f * 2])?);
            }
            let picture = super::film::eye_picture(&cube, &whole, &views[0], tangents[0]);
            let mut lit = vec![1.0; if i == 0 || i == frames { (rate * 0.6) as usize } else { 1 }];
            if calm {
                let steps = |long: std::time::Duration| (long.as_secs_f32() * rate).round() as usize;
                match i {
                    0 => lit.extend((1..=steps(view::FADE_OUT)).map(|k| 1.0 - k as f32 / steps(view::FADE_OUT) as f32)),
                    _ => drop(lit.splice(0..0, (0..steps(view::FADE_IN)).map(|k| k as f32 / steps(view::FADE_IN) as f32))),
                }
            }
            for lit in lit {
                let seen: Vec<u8> = picture.chunks_exact(4).flat_map(|c| [(c[0] as f32 * lit) as u8, (c[1] as f32 * lit) as u8, (c[2] as f32 * lit) as u8, c[3]]).collect();
                shots::write_png(&out.join(format!("{frame:05}.png")), super::film::EYE.0, super::film::EYE.1, &seen)?;
                let there = Wave::at(t, &pace, [1.0; 3]).bright_at() >= AWAY_M;
                let words = if there { Some(named[n % named.len()].clone()) } else { n.checked_sub(1).map(|n| named[n % named.len()].clone()) }.filter(|_| lit == 1.0);
                if let Some((px, pixels, alpha)) = label.frame(words, calm, began + std::time::Duration::from_secs_f32(frame as f32 / rate)) {
                    shots::write_png(&out.join(format!("label-{frame:05}.png")), px[0], px[1], pixels)?;
                    shows += &format!("{frame},{alpha:.3}\n");
                }
                frame += 1;
            }
        }
    }
    std::fs::write(out.join("cost.csv"), cost)?;
    std::fs::write(out.join("label.csv"), shows)?;
    Ok(())
}
