//! AVPlayer against locally written H.264. No helper, game, account or external address.
use objc2_foundation::{NSDate, NSRunLoop};
use orbiters_core::video::CropRect;
use orbiters_video::encoder::{AvEncoder, EncoderConfig};
use orbiters_video::stream::{StreamCommand as Command, StreamOptions, StreamPlayer, StreamState};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn fixture(path: &std::path::Path) {
    let (w, h) = (320, 192);
    let mut enc =
        AvEncoder::open(EncoderConfig { path: path.into(), out_width: w, out_height: h, fps: 30, bitrate_bps: 1_000_000, with_audio: true, fragmented: false })
            .unwrap();
    let mut pixels = vec![0; (w * h * 4) as usize];
    for i in 0..60 {
        let t = i * 10_000_000 / 30;
        for (x, p) in pixels.chunks_exact_mut(4).enumerate() {
            p.copy_from_slice(&if x % (w as usize) < 160 { [240, i as u8, 10, 255] } else { [10, i as u8, 240, 255] });
        }
        enc.write_rgba_frame(&pixels, w, h, 4 * w as usize, false, CropRect { x: 0, y: 0, width: w, height: h }, t, 333_333).unwrap();
        enc.write_audio_pcm(&[0; 6400], t, 333_333).unwrap();
    }
    enc.finalize().unwrap();
}

fn until(player: &StreamPlayer, check: impl Fn(&StreamState) -> bool) -> StreamState {
    let start = Instant::now();
    loop {
        let state = player.state();
        assert!(state.error.is_none() && start.elapsed() < Duration::from_secs(8), "{state:?}");
        if check(&state) {
            return state;
        }
        NSRunLoop::mainRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.01));
    }
}

fn open(url: String) -> StreamPlayer {
    let options = StreamOptions { autoplay: false, volume: 0., max_width: 160, start_at_s: 0.3, ..Default::default() };
    StreamPlayer::open(url, options, Arc::new(|| {})).unwrap()
}

pub fn paused_seek_sound_rate_and_visibility() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("two colours.mp4");
    fixture(&path);
    let player = open(path.display().to_string());
    let first = until(&player, |s| s.frames > 0 && !s.seeking);
    assert!(first.ready && first.paused && first.has_audio && first.seekable(), "{first:?}");
    assert!((first.position_s - 0.3).abs() < 0.04 && (first.duration_s - 2.).abs() < 0.05);
    assert_eq!((first.native_width, first.native_height, first.width, first.height), (320, 192, 160, 96));
    let frame = player.frame_after(0).unwrap();
    assert!(frame.rgba[0] > 200 && frame.rgba[2] < 40 && frame.rgba[3] == 255);
    assert!(frame.rgba[4 * 150 + 2] > 200 && (frame.pts_s - 0.3).abs() < 0.04);
    player.send(Command::Seek { to_s: 0.9, exact: true });
    until(&player, |s| !s.seeking && s.frames > first.frames && s.paused && (s.position_s - 0.9).abs() < 0.04);
    assert!((player.frame_after(frame.serial).unwrap().pts_s - 0.9).abs() < 0.04);
    player.send(Command::Muted(true));
    player.send(Command::Volume(0.25));
    player.send(Command::Shown(false));
    player.send(Command::Rate(1.5));
    player.send(Command::Play);
    let hidden = until(&player, |s| s.playing && s.rate == 1.5 && s.position_s > 1.);
    let later = until(&player, |s| s.position_s > hidden.position_s + 0.1);
    assert_eq!(hidden.frames, later.frames);
    player.send(Command::Pause);
    player.send(Command::Shown(true));
    let paused = until(&player, |s| s.paused && s.frames > later.frames);
    assert!(paused.position_s >= later.position_s && !paused.ended);
    player.send(Command::Volume(0.));
    player.send(Command::Muted(false));
    player.send(Command::Play);
    until(&player, |s| s.ended && !s.playing && s.volume == 0.);
}

fn serve(stream: TcpStream, files: &[(&str, &str, &[u8])]) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let Some((_, mime, body)) = files.iter().find(|f| Some(f.0) == line.split_whitespace().nth(1)) else { return Ok(()) };
    let head = line.starts_with("HEAD ");
    let mut range = None;
    for header in reader.by_ref().lines() {
        let header = header?.to_lowercase();
        if header.is_empty() {
            break;
        }
        if let Some((a, b)) = header.strip_prefix("range: bytes=").and_then(|v| v.split_once('-')) {
            range = Some((a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap_or(body.len() - 1).min(body.len() - 1)));
        }
    }
    let stream = reader.get_mut();
    let data = if let Some((a, b)) = range {
        writeln!(stream, "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {a}-{b}/{}\r", body.len())?;
        &body[a..=b]
    } else {
        writeln!(stream, "HTTP/1.1 200 OK\r")?;
        body
    };
    write!(stream, "Content-Type: {mime}\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", data.len())?;
    if !head {
        stream.write_all(data)?;
    }
    Ok(())
}

pub fn progressive_and_hls_play_from_loopback() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("movie.mp4");
    fixture(&path);
    let movie = std::fs::read(&path).unwrap();
    let helper = dir.path().join("hls");
    assert!(std::process::Command::new("xcrun")
        .args([
            "clang",
            "-fobjc-arc",
            "-Wno-deprecated-declarations",
            "tests/mac_stream/hls.m",
            "-framework",
            "AVFoundation",
            "-framework",
            "CoreMedia",
            "-framework",
            "UniformTypeIdentifiers",
            "-framework",
            "Foundation",
            "-o"
        ])
        .arg(&helper)
        .status()
        .unwrap()
        .success());
    assert!(std::process::Command::new(&helper).current_dir(dir.path()).status().unwrap().success());
    let init = std::fs::read(dir.path().join("init.mp4")).unwrap();
    let part = std::fs::read(dir.path().join("part.m4s")).unwrap();
    let playlist =
        b"#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:2\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:2.0,\npart.m4s\n#EXT-X-ENDLIST\n";
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (end, stop) = std::sync::mpsc::channel::<()>();
    let thread = std::thread::spawn(move || {
        let files = [
            ("/movie.mp4", "video/mp4", movie.as_slice()),
            ("/movie.m3u8", "application/vnd.apple.mpegurl", playlist.as_slice()),
            ("/init.mp4", "video/mp4", init.as_slice()),
            ("/part.m4s", "video/mp4", part.as_slice()),
        ];
        for stream in listener.incoming().flatten() {
            if stop.try_recv().is_err_and(|e| e == std::sync::mpsc::TryRecvError::Disconnected) {
                break;
            }
            let _ = serve(stream, &files);
        }
    });
    for file in ["movie.mp4", "movie.m3u8"] {
        println!("Playing {file}");
        let player = open(format!("http://{addr}/{file}"));
        let start = until(&player, |s| s.frames > 0 && s.paused && !s.seeking);
        assert!(start.seekable() && (start.position_s - 0.3).abs() < 0.05, "{file}: {start:?}");
        player.send(Command::Play);
        until(&player, |s| s.position_s > 0.5 && s.frames > start.frames);
    }
    drop(end);
    let _ = TcpStream::connect(addr);
    thread.join().unwrap();
}
