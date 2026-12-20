//! `orbiters-desktop --hand-player-test --bench …`: the hand player's start and playing cost, timed stage by stage,
//! without a window, a headset or VRChat (batch 1230, stream "video"). Each run prints one line of JSON; the driver
//! (`scripts/video-bench.py`) runs it many times and writes the table.
//!
//! - `press <video id>`: a press of Play on the hand player, as the headset's screen does it (`Session::start`): when the
//!   still picture is ready, when the stream's address is known (the search), when the stream said its size (its first
//!   bytes), when the first picture was decoded and when it was in the overlay's texture (shown). Ends 1.5 s after it.
//! - `direct <address>`: the same for an address played as it is (a direct file link), from the stream's open.
//! - `cost <video id> --seconds N`: plays it, then N seconds each visible (every picture handed to an overlay texture, as
//!   the headset's screen does), hidden under a menu and paused, printing the process's CPU and memory for each.
//!
//! Every run is in the harness's private folders; `ORBITERS_PLAYER_TOOLS` names a folder with the two programs.

use super::{Phase, Session};
use orbiters_video::stream::{StreamOptions, StreamPlayer};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn run(args: &[String]) -> anyhow::Result<()> {
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    match (args.first().map(String::as_str), args.get(1)) {
        (Some("press"), Some(id)) => {
            // `--listed MS`: a list of videos was on screen this long before the press (the app readies its search then).
            if let Some(lead) = value("--listed").and_then(|v| v.parse::<u64>().ok()) {
                hooks::listed();
                std::thread::sleep(Duration::from_millis(lead));
            }
            press(id, args.iter().any(|a| a == "--viewer"))
        }
        (Some("direct"), Some(url)) => direct(url),
        (Some("cost"), Some(id)) => cost(id, value("--seconds").and_then(|v| v.parse().ok()).unwrap_or(20.0)),
        _ => anyhow::bail!("--bench press <id> | direct <address> | cost <id> [--seconds N]"), // i18n: not shown (a developer's command line)
    }
}

fn ms(since: Instant) -> u64 {
    since.elapsed().as_millis() as u64
}

fn opt(v: Option<u64>) -> String {
    v.map_or("null".into(), |v| v.to_string())
}

/// What the headset's screen does with a picture: into the overlay's texture (no SteamVR here).
struct Shown {
    textures: orbiters_openvr::gpu::OverlayTextures,
}

impl Shown {
    fn new() -> anyhow::Result<Self> {
        Ok(Self { textures: orbiters_openvr::gpu::OverlayTextures::new(None).map_err(anyhow::Error::msg)? })
    }

    fn show(&mut self, frame: &orbiters_video::stream::StreamFrame) -> anyhow::Result<()> {
        self.textures
            .write_part(1, &frame.rgba, frame.width, frame.height, [0, 0, frame.width, frame.height])
            .map(|_| ())
            .map_err(|e| anyhow::anyhow!("{e}"))
    }
}

fn press(id: &str, viewer: bool) -> anyhow::Result<()> {
    let mut shown = Shown::new()?;
    let pressed = Instant::now();
    let mut session = if viewer { Session::watch(id, "", 0.0, 0.0) } else { Session::start(id, "", 0.0, 0.0, Arc::new(|| {})) };
    let (mut found, mut metadata, mut decoded, mut first, mut thumb) = (None, None, None, None, None::<u64>);
    let mut seen = 0;
    let deadline = pressed + Duration::from_secs(60);
    let mut failure = None;
    while Instant::now() < deadline {
        session.poll();
        let phase = session.phase();
        if let Phase::Failed(f) = &phase {
            failure = Some(format!("{f:?}"));
            break;
        }
        if found.is_none() && phase == Phase::Playing {
            found = Some(ms(pressed));
        }
        if thumb.is_none() && session.still().is_some() {
            thumb = Some(ms(pressed));
        }
        let state = session.state();
        if metadata.is_none() && state.ready {
            metadata = Some(ms(pressed));
        }
        if decoded.is_none() && state.frames > 0 {
            decoded = Some(ms(pressed));
        }
        if let Some(frame) = session.frame_after(seen) {
            shown.show(&frame)?;
            seen = frame.serial;
            first.get_or_insert(ms(pressed));
        }
        if first.is_some_and(|f| ms(pressed) > f + 1500) {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let format = session.found().map(|f| format!("{} {}x{}", f.format_id, f.width, f.height)).unwrap_or_default();
    println!(
        "{{\"case\":\"press\",\"id\":\"{id}\",\"thumb_ms\":{},\"search_ms\":{},\"metadata_ms\":{},\"decoded_ms\":{},\"shown_ms\":{},\"searches\":{},\"format\":\"{format}\",\"failure\":{}}}",
        opt(thumb),
        opt(found),
        opt(metadata),
        opt(decoded),
        opt(first),
        1 + session.reopened,
        failure.map_or("null".into(), |f| format!("{f:?}"))
    );
    Ok(())
}

fn direct(url: &str) -> anyhow::Result<()> {
    let mut shown = Shown::new()?;
    let pressed = Instant::now();
    let stream = StreamPlayer::open(url.to_string(), StreamOptions { volume: 0.0, ..Default::default() }, Arc::new(|| {}))?;
    let (mut metadata, mut decoded, mut first) = (None, None, None);
    let mut seen = 0;
    let deadline = pressed + Duration::from_secs(30);
    let mut failure = None;
    while Instant::now() < deadline {
        let state = stream.state();
        if let Some(e) = state.error {
            failure = Some(format!("{e:?}"));
            break;
        }
        if metadata.is_none() && state.ready {
            metadata = Some(ms(pressed));
        }
        if decoded.is_none() && state.frames > 0 {
            decoded = Some(ms(pressed));
        }
        if let Some(frame) = stream.frame_after(seen) {
            shown.show(&frame)?;
            seen = frame.serial;
            first.get_or_insert(ms(pressed));
        }
        if first.is_some_and(|f| ms(pressed) > f + 1500) {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    println!(
        "{{\"case\":\"direct\",\"metadata_ms\":{},\"decoded_ms\":{},\"shown_ms\":{},\"failure\":{}}}",
        opt(metadata),
        opt(decoded),
        opt(first),
        failure.map_or("null".into(), |f| format!("{f:?}"))
    );
    Ok(())
}

/// The process's CPU (share of one core) and private memory, over a span.
struct Meter {
    system: sysinfo::System,
    pid: sysinfo::Pid,
}

impl Meter {
    fn new() -> Self {
        let mut meter = Self { system: sysinfo::System::new(), pid: sysinfo::Pid::from_u32(std::process::id()) };
        // sysinfo gives a process's CPU from the second reading on: the first only meets the process.
        let _ = meter.read();
        meter
    }

    fn read(&mut self) -> (f32, f64) {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate};
        self.system.refresh_processes_specifics(ProcessesToUpdate::Some(&[self.pid]), true, ProcessRefreshKind::nothing().with_cpu().with_memory());
        self.system.process(self.pid).map_or((0.0, 0.0), |p| (p.cpu_usage(), p.memory() as f64 / 1_048_576.0))
    }
}

fn cost(id: &str, seconds: f64) -> anyhow::Result<()> {
    let mut shown = Shown::new()?;
    let mut session = Session::start(id, "", 0.0, 0.0, Arc::new(|| {}));
    let mut seen = 0;
    let began = Instant::now();
    while session.state().frames == 0 {
        session.poll();
        anyhow::ensure!(!matches!(session.phase(), Phase::Failed(_)) && began.elapsed() < Duration::from_secs(60), "no picture"); // i18n: not shown (a developer's command line)
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut meter = Meter::new();
    // Settle: the first seconds fill the buffers.
    let settle = Instant::now();
    while settle.elapsed() < Duration::from_secs(3) {
        session.poll();
        if let Some(frame) = session.frame_after(seen) {
            shown.show(&frame)?;
            seen = frame.serial;
        }
        std::thread::sleep(Duration::from_millis(11));
    }
    let format = session.found().map(|f| format!("{} {}x{} {} fps", f.format_id, f.width, f.height, f.fps)).unwrap_or_default(); // i18n: not shown (a developer's command line)
    for state in ["visible", "hidden", "paused"] {
        match state {
            "hidden" => hooks::hidden(&mut session, true),
            "paused" => {
                hooks::hidden(&mut session, false);
                session.pause();
            }
            _ => {}
        }
        let _ = meter.read();
        let start = Instant::now();
        let frames_before = session.state().frames;
        let mut handed = 0u64;
        let mut wall = 0.0;
        // The overlay's turn: about 90 a second, as in a headset.
        while start.elapsed().as_secs_f64() < seconds {
            session.poll();
            // Hidden under a menu, the headset's screen still takes each picture today (`hand_screen.rs`): the hooks say
            // what the screen does in each state.
            if hooks::takes_pictures(&session, state) {
                if let Some(frame) = session.frame_after(seen) {
                    let t = Instant::now();
                    shown.show(&frame)?;
                    wall += t.elapsed().as_secs_f64();
                    seen = frame.serial;
                    handed += 1;
                }
            }
            std::thread::sleep(Duration::from_millis(11));
        }
        let (cpu, mem) = meter.read();
        let decoded = session.state().frames - frames_before;
        println!(
            "{{\"case\":\"cost\",\"id\":\"{id}\",\"format\":\"{format}\",\"state\":\"{state}\",\"t_start_ms\":{},\"seconds\":{seconds},\"cpu_core_pct\":{cpu:.1},\"mem_mb\":{mem:.0},\"pictures_read\":{decoded},\"pictures_handed\":{handed},\"hand_ms\":{:.1}}}",
            began.elapsed().as_millis() as u64 - (seconds * 1000.0) as u64,
            wall * 1000.0
        );
    }
    Ok(())
}

/// What the headset's screen does with the session in each state (`hand_screen.rs`).
mod hooks {
    use super::Session;

    /// Covered by a menu (`true`) or shown again: the screen tells the session (batch 1230).
    pub fn hidden(session: &mut Session, hidden: bool) {
        session.set_shown(!hidden);
    }

    /// Whether the screen takes the session's pictures in `state`: on main in every state (its upload ran whatever the
    /// screen's alpha); since batch 1230 not under a menu.
    pub fn takes_pictures(_session: &Session, state: &str) -> bool {
        state != "hidden"
    }

    /// A list of videos shows: since batch 1230 a yt-dlp starts and waits for the address (the video itself is not
    /// looked up ahead here, to measure the program's start alone).
    pub fn listed() {
        super::super::resolve::warm();
    }
}
