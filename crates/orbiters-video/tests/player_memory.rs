//! What playing a file costs this process, as a video background does it (no sound): its private memory before, playing and closed, and
//! the pictures a second. `PLAYER_MEMORY_VIDEO=<file>`, then `--ignored --nocapture`.
#[test]
#[ignore = "a measurement on a file given by PLAYER_MEMORY_VIDEO"]
fn memory_of_a_playing_video() -> anyhow::Result<()> {
    let Some(path) = std::env::var_os("PLAYER_MEMORY_VIDEO") else { return Ok(()) };
    let seconds = 10u64;
    let before = memory();
    let player = orbiters_video::player::VideoPlayer::open(path.into(), true, None, std::sync::Arc::new(|| {}))?;
    player.set_loop(true);
    let (mut seen, mut pictures) = (0, 0);
    let started = std::time::Instant::now();
    while started.elapsed().as_secs() < seconds {
        std::thread::sleep(std::time::Duration::from_millis(4));
        if let Some(f) = player.take_latest_frame(seen) {
            seen = f.serial;
            pictures += 1;
        }
    }
    let playing = memory();
    drop(player);
    std::thread::sleep(std::time::Duration::from_secs(1));
    let closed = memory();
    println!("private MB: {before:.0} before, {playing:.0} playing, {closed:.0} closed; {:.1} pictures a second", pictures as f64 / seconds as f64);
    Ok(())
}

#[cfg(windows)]
fn memory() -> f64 {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    let mut c = PROCESS_MEMORY_COUNTERS { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    // SAFETY: a structure of ours, with its size.
    unsafe {
        let _ = GetProcessMemoryInfo(windows::Win32::System::Threading::GetCurrentProcess(), &mut c, c.cb);
    }
    c.PagefileUsage as f64 / 1048576.0
}

#[cfg(not(windows))]
fn memory() -> f64 {
    0.0
}
