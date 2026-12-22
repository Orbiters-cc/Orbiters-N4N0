//! `--world-bench <out> --film <dir>` and `--stills <dir>` (batch 1229 budget): what the eye sees while the density moves, without a headset.
//!
//! **Film.** Two overlays side by side on one GPU, the same picture around the person: the old one at the chosen quality's density and rate,
//! the new one under [`super::budget`] (or the one method `--budget` names). A head path crosses every threshold of the motion rule in both
//! directions: still, a slow pan, a fast turn, a dead stop, a turn again, a slow pan, still. At the headset's rate (`--hz`) each frame is the
//! left eye's picture composed from each overlay's cube faces as SteamVR composes them (shots.rs), with each batch shown two frames after it
//! was asked and drawn for the pose of then. The new overlay's controller reads each batch's cost from a calibration drawn back to back
//! first (every 45 degrees of yaw, five densities): a film's batches, spread between pictures composed on the CPU, measure twice their cost
//! (the GPU's clocks), which would judge the controller on the bench's own idling; `--film-measured` feeds it what they measured instead.
//! `--game` (bench.rs) may change the game's load during the film, to show the budget's own steps. Out, per picture: `<picture>-old.rgb` and `-new.rgb` (raw RGB frames, for a video), the frames
//! at each segment's start as PNG, and `<picture>-trace.csv`: per frame the time, head speed, the new density, each eye picture's sharpness
//! (mean squared Laplacian of luma where the picture covers) and the difference between them (PSNR, mean absolute).
//!
//! **Stills.** One wide batch from the start pose at each density from native to the floor, the left eye composed and its middle cut out,
//! beside the same at native, with and without the edge lift: `<picture>-<density>.png`, `<picture>-native.png`.
//!
//! **Versus** (batch 1233). The still left eye at a Quest Pro's own size ([`HEADSET_EYE`]) as each policy settles beside the game of `--game`:
//! `before` (the chosen density and no controller: 0.3.17-nightly.19), `lowered` (nightly.20 to .33) and `shipped`, whole and its middle.

use super::bench::Control;
use super::budget::Budget;
use super::catalog::{self, Capture};
use super::pacing::{self, Pacer};
use super::render::{self, FaceRenderer};
use super::shots::{self, Face};
use super::stereo::{self, Cube, Placement, PlayCamera, V3};
use super::view::{self, Job, Quality, Work, HALF_M, MARGIN, WIDE_MARGIN};
use eframe::wgpu;
use orbiters_openvr::Matrix34;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const START: Matrix34 = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.62], [0.0, 0.0, 1.0, 0.0]] };
/// The eye picture's size: half an Index-like eye's.
const EYE: (u32, u32) = (720, 800);
/// A batch shows this many headset frames after it was asked (the overlay's readiness, about 20 ms).
const LATENCY: u32 = 2;
/// The picture appears over this long first (view::REVEAL): batches go at the rate whatever the head does, and no frame is filmed.
const REVEAL_S: f32 = 0.9;

/// The head's yaw speed (degrees a second, signed) on the film's path at `t` seconds, and what each part is called.
const SEGMENTS: [(f32, f32, f32, &str); 14] = [
    // (from, to, speed at its end; it ramps linearly from the last one's), name
    (0.0, 1.5, 0.0, "still"),
    (1.5, 1.6, 30.0, "slow pan starts"),
    (1.6, 3.0, 30.0, "slow pan 30 deg/s"),
    (3.0, 3.3, 220.0, "speeding up"),
    (3.3, 4.1, 220.0, "fast turn 220 deg/s"),
    (4.1, 4.11, 0.0, "stop dead"),
    (4.11, 5.6, 0.0, "still after the stop"),
    (5.6, 5.8, -150.0, "turning again"),
    (5.8, 6.8, -150.0, "turn 150 deg/s"),
    (6.8, 7.1, -220.0, "speeding up again"),
    (7.1, 7.5, -220.0, "fast turn 220 deg/s"),
    (7.5, 7.8, -45.0, "slowing"),
    (7.8, 9.3, -45.0, "slow pan 45 deg/s"),
    (9.3, 11.0, 0.0, "slowing to still"),
];

fn speed_at(t: f32) -> f32 {
    let mut before = 0.0;
    for (from, to, end, _) in SEGMENTS {
        if t < to {
            let k = ((t - from) / (to - from)).clamp(0.0, 1.0);
            return before + (end - before) * k;
        }
        before = end;
    }
    0.0
}

/// The yaw (radians) at `t`, the speed integrated in millisecond steps.
fn yaw_at(t: f32) -> f32 {
    let steps = (t * 1000.0) as u32;
    (0..steps).map(|i| speed_at(i as f32 / 1000.0)).sum::<f32>().to_radians() / 1000.0
}

/// One overlay of the film: its renderer, cube faces as read back, pacing and controller.
struct Sim {
    renderer: FaceRenderer,
    targets: Vec<wgpu::Texture>,
    faces: Vec<Face>,
    slot: [usize; 6],
    pacer: Pacer,
    budget: Budget,
    /// Faces of a batch drawn, shown from frame `.0`.
    pending: Option<(u32, Vec<(usize, Face)>)>,
    last: Option<([V3; 2], V3)>,
    settling: bool,
    was_still: bool,
    batches: u32,
    scale: f32,
    id: u64,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn film(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pictures: &[(String, PathBuf)],
    quality: Quality,
    tangents: [[f32; 4]; 2],
    control: Control,
    out: PathBuf,
    stills: bool,
) -> anyhow::Result<()> {
    std::fs::create_dir_all(&out)?;
    for (name, file) in pictures {
        let capture = Arc::new(if file.is_dir() { catalog::read_local(file, &Default::default())? } else { shots::load(file, None, None)? });
        eprintln!("{name}: {} splats", capture.gaussians.len());
        if stills {
            still_set(device, queue, &capture, name, quality, tangents, &out)?;
        } else {
            one_film(device, queue, &capture, name, quality, tangents, control, &out)?;
        }
    }
    Ok(())
}

fn read_face(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) -> anyhow::Result<Face> {
    Ok(Face { width: texture.height(), rgba: render::read_texture(device, queue, texture)? })
}

/// The left eye at `view` composed from `faces`, on every core.
fn eye_picture(cube: &Cube, faces: &[Face], view: &Matrix34, tangents: [f32; 4]) -> Vec<u8> {
    eye_picture_at(cube, faces, view, tangents, EYE)
}

fn eye_picture_at(cube: &Cube, faces: &[Face], view: &Matrix34, tangents: [f32; 4], (w, h): (u32, u32)) -> Vec<u8> {
    let threads = std::thread::available_parallelism().map_or(8, |n| n.get()).min(24) as u32;
    let rows = h.div_ceil(threads);
    let parts: Vec<Vec<u8>> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|k| s.spawn(move || shots::compose_rows(cube, faces, view, tangents, 0, w, h, k * rows..((k + 1) * rows).min(h))))
            .collect();
        handles.into_iter().map(|t| t.join().expect("a compose thread")).collect()
    });
    parts.concat()
}

/// Mean squared Laplacian of luma over pixels the picture covers (and all four neighbours do).
fn sharpness(rgba: &[u8], w: u32, h: u32) -> f64 {
    let luma = |i: usize| 0.299 * rgba[i * 4] as f64 + 0.587 * rgba[i * 4 + 1] as f64 + 0.114 * rgba[i * 4 + 2] as f64;
    let covered = |i: usize| rgba[i * 4 + 3] > 0;
    let (mut sum, mut n) = (0.0, 0u64);
    for y in 1..h as usize - 1 {
        for x in 1..w as usize - 1 {
            let i = y * w as usize + x;
            let around = [i - 1, i + 1, i - w as usize, i + w as usize];
            if !covered(i) || around.iter().any(|&j| !covered(j)) {
                continue;
            }
            let l = 4.0 * luma(i) - around.iter().map(|&j| luma(j)).sum::<f64>();
            sum += l * l;
            n += 1;
        }
    }
    sum / n.max(1) as f64
}

/// PSNR (dB) and mean absolute difference (0-255) of RGB between two pictures.
fn difference(a: &[u8], b: &[u8]) -> (f64, f64) {
    let (mut sq, mut abs, mut n) = (0.0f64, 0.0f64, 0u64);
    for (p, q) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        for k in 0..3 {
            let d = p[k] as f64 - q[k] as f64;
            sq += d * d;
            abs += d.abs();
        }
        n += 3;
    }
    let mse = sq / n.max(1) as f64;
    (if mse <= 1e-12 { 99.0 } else { 10.0 * (255.0f64 * 255.0 / mse).log10() }, abs / n.max(1) as f64)
}

fn rgb(rgba: &[u8]) -> Vec<u8> {
    rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect()
}

#[allow(clippy::too_many_arguments)]
fn one_film(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    capture: &Arc<Capture>,
    name: &str,
    quality: Quality,
    tangents: [[f32; 4]; 2],
    control: Control,
    out: &Path,
) -> anyhow::Result<()> {
    let placement = Placement::at(&capture.view, &START);
    let count = capture.gaussians.len();
    let pixels = quality.pixels();
    let width = pixels + 2 * MARGIN;
    let per_tan = quality.wide_per_tan();
    let views0 = shots::eye_views(&START);
    let eyes0 = [stereo::position(&views0[0]), stereo::position(&views0[1])];
    let cube = Cube { center: stereo::scale(stereo::add(eyes0[0], eyes0[1]), 0.5), half: HALF_M, pixels, margin: MARGIN };
    let room = {
        let c = PlayCamera::wide_pair(&views0, tangents, WIDE_MARGIN, per_tan, 3072);
        (c[0].width.max(c[1].width), c[0].height.max(c[1].height))
    };
    let mut sims: Vec<Sim> = Vec::new();
    for k in 0..2 {
        let mut renderer = FaceRenderer::new(device.clone(), queue.clone());
        renderer.time_batches();
        renderer.load(capture)?;
        renderer.wide_room(room, width);
        let targets: Vec<wgpu::Texture> = (0..12).map(|_| render::face_texture(device, width)).collect();
        let refs: Vec<&wgpu::Texture> = targets.iter().collect();
        view::draw(&mut renderer, &Job { id: 0, cube, cube_index: 0, placement, eyes: eyes0, work: Work::Faces((0..6).map(|f| (f, 0)).collect()), count, clip: None, opening: None, wait: 0 }, &refs)?;
        let faces = (0..6).map(|f| read_face(device, queue, &targets[f * 2])).collect::<anyhow::Result<Vec<_>>>()?;
        let _ = renderer.take_times();
        let mut budget = if k == 0 { Budget::with(false, false) } else { control.controller() };
        budget.preset(per_tan);
        sims.push(Sim { renderer, targets, faces, slot: [0; 6], pacer: Pacer::default(), budget, pending: None, last: None, settling: false, was_still: true, batches: 0, scale: 1.0, id: 1 });
    }
    // The heater: the same picture drawn again and again from the start pose while the CPU composes; first, the calibration.
    let mut heater = FaceRenderer::new(device.clone(), queue.clone());
    heater.load(capture)?;
    heater.wide_room(room, width);
    heater.time_batches();
    let calibration = calibrate(&mut heater, &cube, &placement, count, tangents, per_tan, device, width)?;
    eprintln!("{name}: calibration (yaw by 45 degrees, densities {CALIBRATED:?} of the chosen one): {calibration:?}");
    let measured = std::env::args().any(|a| a == "--film-measured");
    let heat_camera = PlayCamera::wide_pair(&views0, tangents, WIDE_MARGIN, per_tan, 3072)[0];
    let hz = control.hz;
    let frames = (11.0 * hz) as u32;
    let base = Instant::now();
    let mut raw = [std::fs::File::create(out.join(format!("{name}-old.rgb")))?, std::fs::File::create(out.join(format!("{name}-new.rgb")))?];
    let mut trace = std::io::BufWriter::new(std::fs::File::create(out.join(format!("{name}-trace.csv")))?);
    writeln!(trace, "frame,t,speed_deg_s,segment,density_new,batches_old,batches_new,sharp_old,sharp_new,sharp_ratio,psnr_db,mean_abs")?;
    let head = |t: f32| shots::turn(&START, yaw_at(t), 0.0);
    let mut prev_look: Option<V3> = None;
    let mut shot_segment: Option<&str> = None;
    for k in 0..frames {
        let t = k as f32 / hz;
        let now = base + Duration::from_secs_f32(t);
        let views = shots::eye_views(&head(t));
        let eyes = [stereo::position(&views[0]), stereo::position(&views[1])];
        let look = stereo::scale(stereo::axis(&head(t), 2), -1.0);
        let speed = prev_look.map_or(0.0, |p: V3| stereo::dot(p, look).clamp(-1.0, 1.0).acos().to_degrees() * hz);
        prev_look = Some(look);
        let quiet = speed < 0.5;
        let moving = speed > 10.0;
        let game = control.game_frames(t, t + 1.0 / hz);
        for sim in sims.iter_mut() {
            sim.budget.headroom.observe(&game);
            // A batch drawn earlier shows now.
            if let Some((at, _)) = &sim.pending {
                if *at <= k {
                    let (_, faces) = sim.pending.take().expect("tested above");
                    for (f, face) in faces {
                        sim.faces[f] = face;
                    }
                }
            }
            sim.budget.motion(now, speed);
            sim.settling |= !sim.was_still && quiet;
            sim.was_still = quiet;
            let rate = sim.budget.rate(quality.rate(), hz);
            sim.pacer.configure(now, rate);
            if sim.pending.is_some() || !sim.pacer.due(now) {
                continue;
            }
            let appearing = t < REVEAL_S;
            let due = appearing
                || sim.last.is_none_or(|(from, l)| {
                    (0..2).any(|e| pacing::translation_due(stereo::length(stereo::sub(eyes[e], from[e])), moving, quiet, sim.settling))
                        || stereo::dot(l, look).clamp(-1.0, 1.0).acos() > view::TURNED
                        || sim.budget.rises(now, 1000.0 / hz as f64)
                });
            if !due {
                continue;
            }
            // Drawn for the pose it shows at.
            let shown_at = k + LATENCY;
            let t_shown = shown_at as f32 / hz;
            let views_then = shots::eye_views(&head(t_shown));
            let eyes_then = [stereo::position(&views_then[0]), stereo::position(&views_then[1])];
            sim.scale = sim.budget.next_scale(now, 1000.0 / hz as f64, appearing);
            sim.renderer.sharpen = Budget::sharpen(sim.scale);
            let cameras = PlayCamera::wide_pair(&views_then, tangents, WIDE_MARGIN, per_tan * sim.scale, 3072);
            let faces: Vec<(usize, usize)> = (0..6).filter(|&f| cameras.iter().any(|c| cube.face_in(f, c))).map(|f| (f, 1 - sim.slot[f])).collect();
            if faces.is_empty() {
                continue;
            }
            for &(f, s) in &faces {
                sim.slot[f] = s;
            }
            sim.settling = false;
            sim.last = Some((eyes, look));
            sim.pacer.admitted(now, sim.id);
            let job = Job { id: sim.id, cube, cube_index: 0, placement, eyes: eyes_then, work: Work::Wide { cameras, faces: faces.clone() }, count, clip: None, opening: None, wait: 0 };
            sim.id += 1;
            let refs: Vec<&wgpu::Texture> = sim.targets.iter().collect();
            view::draw(&mut sim.renderer, &job, &refs)?;
            let gpu = sim.renderer.take_times().map_or(0.0, |t| t.busy_ms);
            let fed = if measured { gpu } else { calibrated(&calibration, yaw_at(t_shown), sim.scale) };
            sim.budget.batch(fed, true);
            if std::env::var_os("ORBITERS_FILM_DEBUG").is_some() {
                eprintln!("frame {k} on {} scale {:.3} gpu {gpu:.3} ms fed {fed:.3} rate {rate:.1} budget {:.2}", sim.budget.on, sim.scale, sim.budget.budget_ms(1000.0 / hz as f64));
            }
            sim.pacer.completed(job.id, job.work.kind(), Duration::from_secs_f64((gpu / 1000.0).max(0.002)));
            let read = faces.iter().map(|&(f, s)| read_face(device, queue, &sim.targets[f * 2 + s]).map(|face| (f, face))).collect::<anyhow::Result<Vec<_>>>()?;
            sim.pending = Some((shown_at, read));
            sim.batches += 1;
        }
        if t < REVEAL_S {
            continue;
        }
        let done = std::sync::atomic::AtomicBool::new(false);
        let pictures: Vec<Vec<u8>> = std::thread::scope(|s| {
            let faces: Vec<&[Face]> = sims.iter().map(|sim| sim.faces.as_slice()).collect();
            let (cube, view, done) = (&cube, &views[0], &done);
            let composing = s.spawn(move || {
                let p: Vec<Vec<u8>> = faces.iter().map(|faces| eye_picture(cube, faces, view, tangents[0])).collect();
                done.store(true, std::sync::atomic::Ordering::SeqCst);
                p
            });
            while !done.load(std::sync::atomic::Ordering::SeqCst) {
                if heater.render_wide(0, &heat_camera, &placement, count).and_then(|_| heater.finish()).is_err() {
                    break;
                }
                let _ = heater.take_times();
            }
            composing.join().expect("the compose thread")
        });
        let (w, h) = EYE;
        let sharp: Vec<f64> = pictures.iter().map(|p| sharpness(p, w, h)).collect();
        let (psnr, mean_abs) = difference(&pictures[0], &pictures[1]);
        let segment = SEGMENTS.iter().find(|s| t < s.1).map_or("end", |s| s.3);
        writeln!(
            trace,
            "{k},{t:.4},{speed:.1},{segment},{:.3},{},{},{:.2},{:.2},{:.4},{psnr:.2},{mean_abs:.3}",
            sims[1].scale,
            sims[0].batches,
            sims[1].batches,
            sharp[0],
            sharp[1],
            sharp[1] / sharp[0].max(1e-9)
        )?;
        for (file, p) in raw.iter_mut().zip(&pictures) {
            file.write_all(&rgb(p))?;
        }
        if shot_segment != Some(segment) {
            shot_segment = Some(segment);
            let both: Vec<u8> = (0..h as usize).flat_map(|y| pictures[0][y * w as usize * 4..(y + 1) * w as usize * 4].iter().chain(pictures[1][y * w as usize * 4..(y + 1) * w as usize * 4].iter()).copied()).collect();
            shots::write_png(&out.join(format!("{name}-{k:04}.png")), 2 * w, h, &both)?;
        }
    }
    eprintln!("{name}: {frames} frames; batches old {} new {}", sims[0].batches, sims[1].batches);
    Ok(())
}

/// The densities the calibration draws, against the chosen quality's.
const CALIBRATED: [f32; 5] = [1.0, 0.85, 0.7, 0.55, 0.4];

/// Each yaw's (every 45 degrees) back-to-back GPU time of a wide batch at each of [`CALIBRATED`]: the median of four after two.
#[allow(clippy::too_many_arguments)]
fn calibrate(renderer: &mut FaceRenderer, cube: &Cube, placement: &Placement, count: usize, tangents: [[f32; 4]; 2], per_tan: f32, device: &wgpu::Device, width: u32) -> anyhow::Result<Vec<[f64; 5]>> {
    let targets: Vec<wgpu::Texture> = (0..12).map(|_| render::face_texture(device, width)).collect();
    let refs: Vec<&wgpu::Texture> = targets.iter().collect();
    // Twenty batches first: the GPU's clocks up before anything is read.
    let views = shots::eye_views(&START);
    let cameras = PlayCamera::wide_pair(&views, tangents, WIDE_MARGIN, per_tan, 3072);
    let faces: Vec<(usize, usize)> = (0..6).filter(|&f| cameras.iter().any(|c| cube.face_in(f, c))).map(|f| (f, 0)).collect();
    let eyes = [stereo::position(&views[0]), stereo::position(&views[1])];
    for _ in 0..20 {
        view::draw(renderer, &Job { id: 0, cube: *cube, cube_index: 0, placement: *placement, eyes, work: Work::Wide { cameras, faces: faces.clone() }, count, clip: None, opening: None, wait: 0 }, &refs)?;
    }
    let _ = renderer.take_times();
    (0..8)
        .map(|y| {
            let views = shots::eye_views(&shots::turn(&START, (y as f32 * 45.0).to_radians(), 0.0));
            let eyes = [stereo::position(&views[0]), stereo::position(&views[1])];
            let mut row = [0.0; 5];
            for (i, scale) in CALIBRATED.iter().enumerate() {
                let cameras = PlayCamera::wide_pair(&views, tangents, WIDE_MARGIN, per_tan * scale, 3072);
                let faces: Vec<(usize, usize)> = (0..6).filter(|&f| cameras.iter().any(|c| cube.face_in(f, c))).map(|f| (f, 0)).collect();
                let mut times = Vec::new();
                for round in 0..6 {
                    view::draw(renderer, &Job { id: 0, cube: *cube, cube_index: 0, placement: *placement, eyes, work: Work::Wide { cameras, faces: faces.clone() }, count, clip: None, opening: None, wait: 0 }, &refs)?;
                    let ms = renderer.take_times().map_or(0.0, |t| t.busy_ms);
                    if round >= 2 {
                        times.push(ms);
                    }
                }
                times.sort_by(f64::total_cmp);
                row[i] = (times[1] + times[2]) / 2.0;
            }
            Ok(row)
        })
        .collect()
}

/// A wide batch's back-to-back cost at `yaw` (radians) and density `scale`, from the calibration: the nearest yaw, linear between densities.
fn calibrated(calibration: &[[f64; 5]], yaw: f32, scale: f32) -> f64 {
    let y = ((yaw.to_degrees() / 45.0).round() as i32).rem_euclid(8) as usize;
    let row = &calibration[y];
    for i in 0..4 {
        let (a, b) = (CALIBRATED[i], CALIBRATED[i + 1]);
        if scale >= b {
            let k = ((a - scale) / (a - b)).clamp(0.0, 1.0) as f64;
            return row[i] + (row[i + 1] - row[i]) * k;
        }
    }
    row[4]
}

/// A Quest Pro's eye through Virtual Desktop at SteamVR's 150 %.
const HEADSET_EYE: (u32, u32) = (3168, 3456);

/// See the module's words on `--versus`. `--yaw <degrees>`: looking that far to the side of the picture's own start.
pub(super) fn versus(device: &wgpu::Device, queue: &wgpu::Queue, pictures: &[(String, PathBuf)], quality: Quality, tangents: [[f32; 4]; 2], control: Control, out: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(out)?;
    let args: Vec<String> = std::env::args().collect();
    let yaw: f32 = args.iter().position(|a| a == "--yaw").and_then(|i| args.get(i + 1)).map(|v| v.parse()).transpose()?.unwrap_or(0.0);
    let mut report = String::from("picture,policy,density,sharpness,psnr_against_before\n");
    for (name, file) in pictures {
        let capture = Arc::new(if file.is_dir() { catalog::read_local(file, &Default::default())? } else { shots::load(file, None, None)? });
        let placement = Placement::at(&capture.view, &START);
        let count = capture.gaussians.len();
        let pixels = quality.pixels();
        let width = pixels + 2 * MARGIN;
        let per_tan = quality.wide_per_tan();
        let views = shots::eye_views(&shots::turn(&START, yaw.to_radians(), 0.0));
        let eyes = [stereo::position(&views[0]), stereo::position(&views[1])];
        let cube = Cube { center: stereo::scale(stereo::add(eyes[0], eyes[1]), 0.5), half: HALF_M, pixels, margin: MARGIN };
        let mut renderer = FaceRenderer::new(device.clone(), queue.clone());
        renderer.time_batches();
        renderer.load(&capture)?;
        let c = PlayCamera::wide_pair(&views, tangents, WIDE_MARGIN, per_tan, 3072);
        renderer.wide_room((c[0].width.max(c[1].width), c[0].height.max(c[1].height)), width);
        let targets: Vec<wgpu::Texture> = (0..12).map(|_| render::face_texture(device, width)).collect();
        let refs: Vec<&wgpu::Texture> = targets.iter().collect();
        let mut before: Option<Vec<u8>> = None;
        for (policy, mut budget) in [("before", Budget::with(false, false)), ("lowered", Budget::with(true, true)), ("shipped", Budget::shipped())] {
            budget.preset(per_tan);
            renderer.sharpen = 0.0;
            view::draw(&mut renderer, &Job { id: 0, cube, cube_index: 0, placement, eyes, work: Work::Faces((0..6).map(|f| (f, 0)).collect()), count, clip: None, opening: None, wait: 0 }, &refs)?;
            let base = Instant::now();
            let mut scale = 1.0;
            // Four seconds of a still head at 30 batches a second: where the controller settles.
            for k in 0..120u32 {
                let t = k as f32 / 30.0;
                budget.headroom.observe(&control.game_frames(t, t + 1.0 / 30.0));
                scale = budget.next_scale(base + Duration::from_secs_f32(t), control.frame_ms(), k < 30);
                renderer.sharpen = Budget::sharpen(scale);
                let cameras = PlayCamera::wide_pair(&views, tangents, WIDE_MARGIN, per_tan * scale, 3072);
                let faces: Vec<(usize, usize)> = (0..6).filter(|&f| cameras.iter().any(|c| cube.face_in(f, c))).map(|f| (f, 0)).collect();
                view::draw(&mut renderer, &Job { id: 1, cube, cube_index: 0, placement, eyes, work: Work::Wide { cameras, faces }, count, clip: None, opening: None, wait: 0 }, &refs)?;
                budget.batch(renderer.take_times().map_or(0.0, |t| t.busy_ms), true);
            }
            let faces = (0..6).map(|f| read_face(device, queue, &targets[f * 2])).collect::<anyhow::Result<Vec<_>>>()?;
            let (w, h) = HEADSET_EYE;
            let whole = eye_picture_at(&cube, &faces, &views[0], tangents[0], HEADSET_EYE);
            shots::write_png(&out.join(format!("{name}-{policy}-eye.png")), w, h, &whole)?;
            let (cw, ch) = (1200u32, 1200u32);
            // Straight ahead, not the middle of the eye's lopsided view.
            let ahead = |low: f32, high: f32, n: u32| (-low / (high - low) * n as f32) as u32;
            let (x0, y0) = ((ahead(tangents[0][0], tangents[0][1], w)).saturating_sub(cw / 2).min(w - cw), (ahead(tangents[0][2], tangents[0][3], h)).saturating_sub(ch / 2).min(h - ch));
            let cut: Vec<u8> = (y0..y0 + ch).flat_map(|y| whole[((y * w + x0) * 4) as usize..((y * w + x0 + cw) * 4) as usize].iter().copied()).collect();
            shots::write_png(&out.join(format!("{name}-{policy}-middle.png")), cw, ch, &cut)?;
            let psnr = before.as_ref().map_or(99.0, |b| difference(b, &whole).0);
            report += &format!("{name},{policy},{scale:.3},{:.2},{psnr:.2}\n", sharpness(&whole, w, h));
            if policy == "before" {
                before = Some(whole);
            }
        }
    }
    std::fs::write(out.join("versus.csv"), &report)?;
    print!("{report}");
    Ok(())
}

/// The densities a still is drawn at, against native (the Index-like eye's 548 pixels per unit of tangent).
const STILL_DENSITIES: [f32; 6] = [1.0, 0.88, 0.75, 0.62, 0.5, 0.4];
const NATIVE_PER_TAN: f32 = 548.0;

fn still_set(device: &wgpu::Device, queue: &wgpu::Queue, capture: &Arc<Capture>, name: &str, quality: Quality, tangents: [[f32; 4]; 2], out: &Path) -> anyhow::Result<()> {
    let placement = Placement::at(&capture.view, &START);
    let count = capture.gaussians.len();
    let pixels = quality.pixels();
    let width = pixels + 2 * MARGIN;
    let views = shots::eye_views(&START);
    let eyes = [stereo::position(&views[0]), stereo::position(&views[1])];
    let cube = Cube { center: stereo::scale(stereo::add(eyes[0], eyes[1]), 0.5), half: HALF_M, pixels, margin: MARGIN };
    let mut renderer = FaceRenderer::new(device.clone(), queue.clone());
    renderer.load(capture)?;
    let room = {
        let c = PlayCamera::wide_pair(&views, tangents, WIDE_MARGIN, NATIVE_PER_TAN, 3072);
        (c[0].width.max(c[1].width), c[0].height.max(c[1].height))
    };
    renderer.wide_room(room, width);
    let targets: Vec<wgpu::Texture> = (0..12).map(|_| render::face_texture(device, width)).collect();
    let refs: Vec<&wgpu::Texture> = targets.iter().collect();
    let mut report = String::from("density,per_tan,lift,sharpness,psnr_vs_native\n");
    let mut native: Option<Vec<u8>> = None;
    // The middle of the eye's picture, where the capture is: 360 × 400.
    let (w, h) = EYE;
    let cut = |p: &[u8]| -> Vec<u8> { (h / 4..h / 4 + h / 2).flat_map(|y| p[((y * w + w / 4) * 4) as usize..((y * w + w / 4 + w / 2) * 4) as usize].iter().copied()).collect() };
    for density in STILL_DENSITIES {
        for lift in [false, true] {
            if density == 1.0 && lift {
                continue;
            }
            let per_tan = NATIVE_PER_TAN * density;
            // The lift is against the chosen quality's density, as the overlay applies it; at native and above it, none.
            let scale = (per_tan / quality.wide_per_tan()).min(1.0);
            renderer.sharpen = if lift { Budget::sharpen(scale) } else { 0.0 };
            view::draw(&mut renderer, &Job { id: 0, cube, cube_index: 0, placement, eyes, work: Work::Faces((0..6).map(|f| (f, 0)).collect()), count, clip: None, opening: None, wait: 0 }, &refs)?;
            let cameras = PlayCamera::wide_pair(&views, tangents, WIDE_MARGIN, per_tan, 3072);
            let faces: Vec<(usize, usize)> = (0..6).filter(|&f| cameras.iter().any(|c| cube.face_in(f, c))).map(|f| (f, 0)).collect();
            view::draw(&mut renderer, &Job { id: 1, cube, cube_index: 0, placement, eyes, work: Work::Wide { cameras, faces }, count, clip: None, opening: None, wait: 0 }, &refs)?;
            let faces = (0..6).map(|f| read_face(device, queue, &targets[f * 2])).collect::<anyhow::Result<Vec<_>>>()?;
            let picture = cut(&eye_picture(&cube, &faces, &views[0], tangents[0]));
            let sharp = sharpness(&picture, w / 2, h / 2);
            let psnr = native.as_ref().map_or(99.0, |n| difference(n, &picture).0);
            report += &format!("{density},{per_tan:.0},{},{sharp:.2},{psnr:.2}\n", renderer.sharpen);
            let label = if density == 1.0 { "native".to_string() } else { format!("{:03}{}", (density * 100.0).round(), if lift { "-lift" } else { "" }) };
            shots::write_png(&out.join(format!("{name}-{label}.png")), w / 2, h / 2, &picture)?;
            if density == 1.0 {
                native = Some(picture);
            }
        }
    }
    std::fs::write(out.join(format!("{name}-stills.csv")), report)?;
    Ok(())
}
