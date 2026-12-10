//! Benchmarks GPU 1080p60 H.264 + AAC Fragmented MP4 encoding on a synthetic D3D11 texture source, and optionally
//! saves a short sample `.mp4` (pass output path as argv[1]).

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use orbiters_core::video::{target_bitrate_bps, CropRect, VideoFps, VideoQuality};
    use orbiters_video::encoder::{create_synthetic_bgra_texture, create_video_device, EncoderConfig, MfEncoder};
    use orbiters_video::mixer::{CHUNK_DURATION_100NS, CHUNK_FRAMES, SAMPLE_RATE};
    use orbiters_video::probe_mp4;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

    let out_path = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("orbiters-video-bench.mp4"));

    let (w, h, fps, seconds) = (1920u32, 1080u32, 60u32, 3u32);
    let total_frames = (fps * seconds) as u64;
    let bitrate = target_bitrate_bps(w, h, VideoFps::Fps60, VideoQuality::Balanced);

    // Pre-generate 60 animated 1080p BGRA textures on GPU so we measure pure GPU video processing + encoding cost,
    // not CPU pixel synthesis!
    let (dev, ctx) = create_video_device()?;
    let mut textures = Vec::with_capacity(60);
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    for f in 0..60u32 {
        let bar_x = ((f * 32) % w) as usize;
        for y in 0..h as usize {
            let fy = y as f32 / h as f32;
            let row = y * w as usize * 4;
            for x in 0..w as usize {
                let i = row + x * 4;
                let in_bar = x >= bar_x && x < (bar_x + 80).min(w as usize);
                let in_box = (x as i32 - (w / 2) as i32).abs() < 304 && (y as i32 - (h / 2) as i32).abs() < 540;
                let (r, g, b) = if in_bar {
                    (0x00, 0xda, 0x6d) // Orbiters mint sweep
                } else if in_box {
                    ((24.0 + 48.0 * (x as f32 / w as f32)) as u8, (30.0 + 90.0 * (1.0 - fy)) as u8, (64.0 + 110.0 * fy) as u8)
                } else {
                    (18, 22, 28)
                };
                bgra[i] = b;
                bgra[i + 1] = g;
                bgra[i + 2] = r;
                bgra[i + 3] = 255;
            }
        }
        textures.push(create_synthetic_bgra_texture(&dev, w, h, &bgra)?);
    }

    let mut enc = MfEncoder::open(
        EncoderConfig {
            path: out_path.clone(),
            out_width: w,
            out_height: h,
            fps,
            bitrate_bps: bitrate,
            with_audio: true,
            fragmented: true,
        },
        Some((dev, ctx)),
    )?;

    let ft_ns = |ft: FILETIME| (((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)) * 100;
    let proc_cpu_ns = || unsafe {
        let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let _ = GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u);
        ft_ns(k) + ft_ns(u)
    };

    let cpu_before = proc_cpu_ns();
    let wall_start = Instant::now();
    let frame_dur = 10_000_000 / fps as i64;
    let frame_period = Duration::from_nanos(1_000_000_000 / fps as u64);
    let crop = CropRect { x: 0, y: 0, width: w, height: h };
    let mut frame_ms = Vec::with_capacity(total_frames as usize);
    let mut audio_idx = 0u64;
    let mut pcm = vec![0u8; CHUNK_FRAMES * 4];

    for f in 0..total_frames {
        let target_at = wall_start + frame_period * f as u32;
        if let Some(wait) = target_at.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        let t0 = Instant::now();
        let pts = f as i64 * frame_dur;
        enc.write_gpu_frame(&textures[(f % 60) as usize], crop, pts, frame_dur)?;
        while (audio_idx as i64) * CHUNK_DURATION_100NS <= pts {
            // Pleasant two-tone C5/G5 chord fading softly in/out.
            for i in 0..CHUNK_FRAMES {
                let n = audio_idx * CHUNK_FRAMES as u64 + i as u64;
                let t = n as f64 / SAMPLE_RATE as f64;
                let env = (t / 0.15).min(1.0) * ((seconds as f64 - t).max(0.0) / 0.2).min(1.0);
                let l = ((2.0 * std::f64::consts::PI * 523.25 * t).sin() * 0.18 + (2.0 * std::f64::consts::PI * 659.25 * t).sin() * 0.12) * env;
                let r = ((2.0 * std::f64::consts::PI * 523.25 * t).sin() * 0.12 + (2.0 * std::f64::consts::PI * 783.99 * t).sin() * 0.18) * env;
                let ql = (l * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
                let qr = (r * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
                pcm[i * 4..i * 4 + 2].copy_from_slice(&ql.to_le_bytes());
                pcm[i * 4 + 2..i * 4 + 4].copy_from_slice(&qr.to_le_bytes());
            }
            enc.write_audio_pcm(&pcm, audio_idx as i64 * CHUNK_DURATION_100NS, CHUNK_DURATION_100NS)?;
            audio_idx += 1;
        }
        frame_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }

    let stats = enc.finalize()?;
    let wall_s = wall_start.elapsed().as_secs_f64();
    let cpu_s = (proc_cpu_ns().saturating_sub(cpu_before)) as f64 / 1e9;
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64;
    let cpu_pct_total = (cpu_s / wall_s) * 100.0 / cores;
    let cpu_pct_one_core = (cpu_s / wall_s) * 100.0;

    frame_ms.sort_by(|a, b| a.total_cmp(b));
    let mean_ms = frame_ms.iter().sum::<f64>() / frame_ms.len() as f64;
    let p95_ms = frame_ms[(frame_ms.len() * 95 / 100).min(frame_ms.len() - 1)];
    let max_ms = *frame_ms.last().unwrap_or(&0.0);
    let info = probe_mp4(&out_path)?;

    println!("output: {}", out_path.display());
    println!("hardware_encoder: {} fragmented: {}", stats.hardware_encoder, stats.fragmented);
    println!("encoded: {}x{} {} frames in {:.3}s ({:.1} fps), size {:.2} MB", info.width, info.height, info.video_frames, wall_s, stats.video_frames as f64 / wall_s, info.bytes as f64 / (1024.0 * 1024.0));
    println!("probe: duration {:.3}s, audio={} ({} packets)", info.duration_s, info.has_audio, info.audio_packets);
    println!("frame_time_ms: mean={:.2} p95={:.2} max={:.2}", mean_ms, p95_ms, max_ms);
    println!("cpu: {:.2}% of whole machine ({:.1}% of 1 core, {:.0} logical cores)", cpu_pct_total, cpu_pct_one_core, cores);
    Ok(())
}
