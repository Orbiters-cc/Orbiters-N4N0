//! Measures the hand player's engine on one stream address, without a window:
//! `stream_probe <url> [--seconds N] [--seek-test] [--muted] [--max-height 720]`.
//!
//! Prints a line every 10 s: pictures a second, the drift of the stream clock against the wall clock since the last start
//! or seek, the process's working set, and at the end a summary. With `--seek-test` it seeks to 30 s, 180 s, +10 s, -10 s
//! and says how long each took to show a picture at the new place.

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use orbiters_video::stream::{StreamCommand, StreamOptions, StreamPlayer};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let args: Vec<String> = std::env::args().collect();
    let url = args.get(1).cloned().ok_or_else(|| anyhow::anyhow!("usage: stream_probe <url> [--seconds N] [--seek-test] [--muted]"))?;
    let flag = |name: &str| args.iter().any(|a| a == name);
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<f64>().ok());
    let seconds = value("--seconds").unwrap_or(30.0);
    let max_height = value("--max-height").unwrap_or(720.0) as u32;
    let options = StreamOptions { volume: if flag("--muted") { 0.0 } else { 0.3 }, max_height, max_width: max_height * 16 / 9, ..Default::default() };
    let opened = Instant::now();
    let player = StreamPlayer::open(url, options, Arc::new(|| {}))?;

    let mut seen = 0u64;
    let mut pictures = 0u64;
    let mut window_pictures = 0u64;
    let mut last_report = Instant::now();
    // The drift anchor: (wall, stream position) when it last started moving steadily.
    let mut anchor: Option<(Instant, f64)> = None;
    let mut worst_drift_ms = 0f64;
    let mut seek_plan: Vec<(f64, bool)> = if flag("--seek-test") { vec![(30.0, false), (180.0, false), (10.0, true), (-10.0, true)] } else { Vec::new() };
    let mut seek_asked: Option<(Instant, f64)> = None;
    let mut next_seek_at = Duration::from_secs(12);
    let mut first_ws = None;
    loop {
        std::thread::sleep(Duration::from_millis(5));
        let state = player.state();
        if let Some(e) = &state.error {
            println!("ERROR {e:?} after {:.1} s", opened.elapsed().as_secs_f64());
            break;
        }
        if let Some(frame) = player.frame_after(seen) {
            seen = frame.serial;
            pictures += 1;
            window_pictures += 1;
            if let Some((asked, to)) = seek_asked {
                if (frame.pts_s - to).abs() < 1.0 && !state.seeking {
                    println!("seek to {to:.1} s: a picture at {:.3} s after {} ms", frame.pts_s, asked.elapsed().as_millis());
                    seek_asked = None;
                    anchor = None;
                }
            }
            if pictures == 1 {
                println!("first picture {}x{} after {} ms (stream {}x{}, live {}, duration {:.1} s, ready {}, sound {})", frame.width, frame.height, opened.elapsed().as_millis(), state.native_width, state.native_height, state.live, state.duration_s, state.ready, state.has_audio);
            }
        }
        if state.playing && !state.buffering && !state.seeking && seek_asked.is_none() {
            match anchor {
                None if state.frames > 30 => anchor = Some((Instant::now(), state.position_s)),
                None => {}
                Some((wall, pos)) => {
                    let drift = (state.position_s - pos) - wall.elapsed().as_secs_f64() * state.rate;
                    if wall.elapsed() > Duration::from_secs(2) {
                        worst_drift_ms = worst_drift_ms.max((drift * 1000.0).abs());
                    }
                }
            }
        } else if !state.playing || state.buffering {
            anchor = None;
        }
        if !seek_plan.is_empty() && opened.elapsed() >= next_seek_at && seek_asked.is_none() && state.ready {
            let (to, relative) = seek_plan.remove(0);
            let target = if relative { state.position_s + to } else { to };
            player.send(StreamCommand::Seek { to_s: target, exact: true });
            seek_asked = Some((Instant::now(), target));
            next_seek_at = opened.elapsed() + Duration::from_secs(8);
        }
        if last_report.elapsed() >= Duration::from_secs(10) {
            let ws = working_set_mb();
            first_ws.get_or_insert(ws);
            let drift = anchor.map(|(wall, pos)| ((state.position_s - pos) - wall.elapsed().as_secs_f64() * state.rate) * 1000.0);
            println!(
                "t={:>5.0} s pos={:>7.2} s fps={:>5.1} drift={} ws={ws:.0} MB buffering={} rate={}",
                opened.elapsed().as_secs_f64(),
                state.position_s,
                window_pictures as f64 / last_report.elapsed().as_secs_f64(),
                drift.map_or("-".into(), |d| format!("{d:+.1} ms")),
                state.buffering,
                state.rate,
            );
            window_pictures = 0;
            last_report = Instant::now();
        }
        if opened.elapsed().as_secs_f64() >= seconds {
            break;
        }
    }
    let state = player.state();
    println!(
        "SUMMARY pictures={pictures} first_frame_ms={:?} worst_drift_ms={worst_drift_ms:.1} ws_first={:.0} ws_last={:.0} MB",
        state.first_frame_ms,
        first_ws.unwrap_or(0.0),
        working_set_mb()
    );
    drop(player);
    std::thread::sleep(Duration::from_secs(2));
    println!("after close ws={:.0} MB", working_set_mb());
    Ok(())
}

#[cfg(windows)]
fn working_set_mb() -> f64 {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    unsafe {
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb);
    }
    c.WorkingSetSize as f64 / 1048576.0
}

#[cfg(not(windows))]
fn main() {}
