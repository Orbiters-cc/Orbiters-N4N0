//! A YouTube video to the address of a stream Media Foundation plays, found the way VRChat's world players find theirs:
//! with yt-dlp, asking for an MP4 picture with sound in one stream (`(mp4/best)[height<=?H]`, as VRChat's AVPro players
//! ask). Two additions keep it working where VRChat's own copy of yt-dlp currently fails on YouTube (notes-player-tech
//! A.1): QuickJS answers YouTube's JavaScript challenge, and the `web_embedded` client adds the H.264 + AAC HLS streams
//! up to 1080p (`default` keeps the 360p MP4 for videos that cannot be embedded). AV1 and VP9 are left out, so a computer
//! without Microsoft's optional codecs still plays everything.
//!
//! - One resolve per video at a time; others asking for the same video wait for it and share the answer.
//! - Addresses are kept until 30 minutes before they expire (YouTube's last about 6 hours).
//! - A video that cannot be played (private, age-restricted, region-locked, removed) is remembered for 10 minutes, so
//!   pressing again or several people joining never asks YouTube again and again.

use orbiters_core::locks::*;
use std::collections::HashMap;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A playable stream.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub video_id: String,
    pub url: String,
    pub format_id: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub live: bool,
    /// Seconds, when known (not for live streams).
    pub duration_s: Option<f64>,
    pub title: String,
    /// When the address stops working (unix seconds), from its `expire` parameter.
    pub expires_unix: Option<u64>,
}

/// Why a video gives no stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolveError {
    /// Not an 11-character YouTube video id.
    NotAVideo,
    /// The programs could not be readied (no network, disk); the detail is for the log.
    Tools(String),
    Private,
    AgeRestricted,
    Region,
    Removed,
    MembersOnly,
    /// A premiere or a live stream that has not started.
    NotYet,
    /// YouTube asks this computer's address to prove it is not a bot.
    BotCheck,
    Network,
    /// Anything else yt-dlp said (first error line, for the log).
    Other(String),
}

impl ResolveError {
    /// A lasting answer about the video itself (remembered for a while), as opposed to a passing trouble.
    pub fn lasting(&self) -> bool {
        matches!(self, Self::Private | Self::AgeRestricted | Self::Region | Self::Removed | Self::MembersOnly | Self::NotAVideo)
    }
}

/// Whether `id` is a YouTube video id (11 characters of `[A-Za-z0-9_-]`).
pub fn is_video_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// How a stream is asked for. `Quick`: YouTube's VR app's client, which needs no JavaScript challenge solved (about 4 s
/// instead of 15-25 s with QuickJS, measured in batch 1214) but offers only its 360p stream with sound; `Full`: the web
/// clients, up to 720p (what the player moves to once found).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Speed {
    Quick,
    Full,
}

/// The arguments given to yt-dlp for `video_id`, at most `max_height` lines tall.
pub fn arguments(video_id: &str, quickjs: &Path, max_height: u32, speed: Speed) -> Vec<String> {
    vec![
        "--ignore-config".into(),
        "--no-warnings".into(),
        "--no-playlist".into(),
        "--no-cache-dir".into(),
        "--no-progress".into(),
        "--encoding".into(),
        "utf-8".into(),
        "--js-runtimes".into(),
        format!("quickjs:{}", quickjs.display()),
        "--extractor-args".into(),
        match speed {
            Speed::Quick => "youtube:player_client=android_vr".into(),
            Speed::Full => "youtube:player_client=default,web_embedded".into(),
        },
        "-f".into(),
        format!("(mp4/best)[height<=?{max_height}][height>=?64][width>=?64][vcodec!^=av01][vcodec!~='(vp9|vp09)']"),
        "--print".into(),
        "%(format_id)s|%(width)s|%(height)s|%(fps)s|%(is_live)s|%(duration)s|%(title)s".into(),
        "--print".into(),
        "urls".into(),
        "--".into(),
        format!("https://www.youtube.com/watch?v={video_id}"),
    ]
}

/// Reads yt-dlp's answer: the description line, then the address.
pub fn parse(video_id: &str, stdout: &str) -> Option<Resolved> {
    let mut lines = stdout.lines().map(str::trim).filter(|l| !l.is_empty());
    let info = lines.find(|l| l.contains('|'))?;
    let url = lines.find(|l| l.starts_with("https://"))?.to_string();
    let mut parts = info.splitn(7, '|');
    let format_id = parts.next()?.to_string();
    let number = |s: Option<&str>| s.and_then(|v| v.parse::<f64>().ok());
    let width = number(parts.next()).unwrap_or(0.0) as u32;
    let height = number(parts.next()).unwrap_or(0.0) as u32;
    let fps = number(parts.next()).unwrap_or(0.0);
    let live = parts.next() == Some("True");
    let duration_s = number(parts.next()).filter(|d| *d > 0.0);
    let title = parts.next().unwrap_or_default().to_string();
    let expires_unix = expiry(&url);
    Some(Resolved { video_id: video_id.into(), url, format_id, width, height, fps, live, duration_s, title, expires_unix })
}

/// The `expire` parameter of a googlevideo address (`.../expire/<n>/...` in HLS manifests, `expire=<n>` otherwise).
pub fn expiry(url: &str) -> Option<u64> {
    let after = url.split_once("/expire/").map(|(_, r)| r).or_else(|| url.split_once("expire=").map(|(_, r)| r))?;
    after.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

/// What yt-dlp's error says, in our words.
pub fn classify(stderr: &str) -> ResolveError {
    let text = stderr.to_ascii_lowercase();
    let has = |s: &str| text.contains(s);
    if has("private video") {
        ResolveError::Private
    } else if has("confirm your age") || has("age-restricted") || has("inappropriate for some users") {
        ResolveError::AgeRestricted
    } else if has("available in your country") || has("geo restriction") || has("blocked it in your country") {
        ResolveError::Region
    } else if has("members-only") || has("join this channel") {
        ResolveError::MembersOnly
    } else if has("premieres in") || has("live event will begin") || has("this live event will") {
        ResolveError::NotYet
    } else if has("not a bot") || has("sign in to confirm") {
        ResolveError::BotCheck
    } else if has("video unavailable") || has("has been removed") || has("account associated with this video has been terminated") || has("is not available") {
        ResolveError::Removed
    } else if has("unable to download") || has("getaddrinfo") || has("timed out") || has("connection") || has("network") {
        ResolveError::Network
    } else {
        let line = stderr.lines().find(|l| l.contains("ERROR")).unwrap_or(stderr.lines().next().unwrap_or("")).trim();
        ResolveError::Other(line.chars().take(300).collect())
    }
}

const KEEP_FAILURE: Duration = Duration::from_secs(600);
/// How long yt-dlp may take before it is stopped.
const TIMEOUT: Duration = Duration::from_secs(45);

enum Entry {
    Running,
    Done(Result<Resolved, ResolveError>, Instant),
}

struct Cache {
    entries: Mutex<HashMap<(String, u32, Speed), Entry>>,
    changed: Condvar,
}

fn cache() -> &'static Cache {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    CACHE.get_or_init(|| Cache { entries: Mutex::new(HashMap::new()), changed: Condvar::new() })
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Whether a kept answer still holds.
fn still_good(result: &Result<Resolved, ResolveError>, at: Instant) -> bool {
    match result {
        Ok(r) => r.expires_unix.is_none_or(|e| e > unix_now() + 30 * 60) && at.elapsed() < Duration::from_secs(5 * 3600),
        Err(e) => e.lasting() && at.elapsed() < KEEP_FAILURE,
    }
}

/// The stream of `video_id`, at most `max_height` lines tall. Blocking (seconds): call it from a worker. `fresh` asks
/// again even when an answer is kept (an address that stopped working).
pub fn resolve(video_id: &str, max_height: u32, fresh: bool, speed: Speed) -> Result<Resolved, ResolveError> {
    if !is_video_id(video_id) {
        return Err(ResolveError::NotAVideo);
    }
    let key = (video_id.to_string(), max_height, speed);
    let cache = cache();
    {
        let mut entries = cache.entries.locked();
        loop {
            match entries.get(&key) {
                Some(Entry::Running) => entries = cache.changed.wait(entries).unwrap_or_else(|p| p.into_inner()),
                Some(Entry::Done(result, at)) if !fresh && still_good(result, *at) => return result.clone(),
                _ => break,
            }
        }
        entries.insert(key.clone(), Entry::Running);
    }
    let result = run(video_id, max_height, speed);
    if let Err(e) = &result {
        eprintln!("[hand player] {video_id}: no stream ({e:?})"); // i18n: not shown (log)
    }
    cache.entries.locked().insert(key, Entry::Done(result.clone(), Instant::now()));
    cache.changed.notify_all();
    result
}

fn run(video_id: &str, max_height: u32, speed: Speed) -> Result<Resolved, ResolveError> {
    let stop = std::sync::atomic::AtomicBool::new(false);
    let tools = super::tools::ensure(&stop).map_err(ResolveError::Tools)?;
    let mut command = Command::new(&tools.yt_dlp);
    command
        .args(arguments(video_id, &tools.quickjs, max_height, speed))
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUTF8", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let started = Instant::now();
    let child = command.spawn().map_err(|e| ResolveError::Tools(e.to_string()))?;
    let child = Arc::new(Mutex::new(Some(child)));
    // A watchdog stops a yt-dlp that hangs (a network that never answers).
    let watched = child.clone();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let watchdog = std::thread::spawn(move || {
        if done_rx.recv_timeout(TIMEOUT).is_err() {
            if let Some(c) = watched.locked().as_mut() {
                let _ = c.kill();
            }
        }
    });
    let output = {
        let taken = child.locked().take();
        match taken {
            Some(c) => c.wait_with_output(),
            None => return Err(ResolveError::Network),
        }
    };
    let _ = done_tx.send(());
    let _ = watchdog.join();
    let output = output.map_err(|e| ResolveError::Tools(e.to_string()))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    eprintln!("[hand player] {video_id}: yt-dlp answered in {} ms", started.elapsed().as_millis()); // i18n: not shown (log)
    if started.elapsed() >= TIMEOUT {
        return Err(ResolveError::Network);
    }
    match parse(video_id, &stdout) {
        Some(resolved) if output.status.success() => Ok(resolved),
        _ => Err(classify(&stderr)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_youtube_video_ids_are_asked_for() {
        assert!(is_video_id("aqz-KE-bpKQ"));
        assert!(is_video_id("jNQXAC9IVRw"));
        assert!(!is_video_id("aqz-KE-bpK"));
        assert!(!is_video_id("aqz KE-bpKQ"));
        assert!(!is_video_id("--exec=calc"));
        assert_eq!(resolve("not a video", 720, false, Speed::Quick), Err(ResolveError::NotAVideo));
    }

    #[test]
    fn the_arguments_ask_what_vrchat_s_players_ask_plus_the_challenge_runtime() {
        assert!(arguments("aqz-KE-bpKQ", Path::new("C:/tools/qjs.exe"), 720, Speed::Quick).join(" ").contains("youtube:player_client=android_vr"));
        let args = arguments("aqz-KE-bpKQ", Path::new("C:/tools/qjs.exe"), 720, Speed::Full);
        let joined = args.join(" ");
        assert!(joined.contains("(mp4/best)[height<=?720][height>=?64][width>=?64]"));
        assert!(joined.contains("[vcodec!^=av01]"));
        assert!(joined.contains("quickjs:C:/tools/qjs.exe"));
        assert!(joined.contains("youtube:player_client=default,web_embedded"));
        assert!(args.contains(&"--ignore-config".to_string()), "a user's own yt-dlp configuration never changes ours");
        // The address comes after `--`: nothing in it is ever read as an option.
        let dashes = args.iter().position(|a| a == "--").unwrap();
        assert_eq!(args[dashes + 1], "https://www.youtube.com/watch?v=aqz-KE-bpKQ");
        assert_eq!(dashes + 2, args.len());
    }

    #[test]
    fn yt_dlp_s_answer_is_read_title_bars_included() {
        let out = "301|1920|1080|60.0|False|635|Big Buck Bunny | 60fps\nhttps://manifest.googlevideo.com/api/manifest/hls_playlist/expire/1797156820/ei/x/itag/301/index.m3u8\n";
        let r = parse("aqz-KE-bpKQ", out).unwrap();
        assert_eq!((r.format_id.as_str(), r.width, r.height, r.fps, r.live), ("301", 1920, 1080, 60.0, false));
        assert_eq!(r.duration_s, Some(635.0));
        assert_eq!(r.title, "Big Buck Bunny | 60fps");
        assert_eq!(r.expires_unix, Some(1797156820));
        let live = parse("36YnV9STBqc", "96|1920|1080|30|True|NA|Live\nhttps://rr1.googlevideo.com/videoplayback?expire=1797156875&ei=q\n").unwrap();
        assert!(live.live);
        assert_eq!(live.duration_s, None);
        assert_eq!(live.expires_unix, Some(1797156875));
        assert!(parse("x", "WARNING: something\n").is_none());
    }

    #[test]
    fn youtube_s_refusals_are_told_apart_and_only_lasting_ones_are_kept() {
        assert_eq!(classify("ERROR: [youtube] abc: Private video. Sign in if you've been granted access"), ResolveError::Private);
        assert_eq!(classify("ERROR: [youtube] abc: Sign in to confirm your age. This video may be inappropriate for some users."), ResolveError::AgeRestricted);
        assert_eq!(classify("ERROR: [youtube] abc: Sign in to confirm you’re not a bot. Use --cookies"), ResolveError::BotCheck);
        assert_eq!(classify("ERROR: [youtube] abc: Video unavailable. This video has been removed by the uploader"), ResolveError::Removed);
        assert_eq!(classify("ERROR: [youtube] abc: The uploader has not made this video available in your country"), ResolveError::Region);
        assert_eq!(classify("ERROR: [youtube] abc: Premieres in 3 hours"), ResolveError::NotYet);
        assert_eq!(classify("ERROR: Unable to download API page: <urlopen error [Errno 11001] getaddrinfo failed>"), ResolveError::Network);
        assert!(ResolveError::Private.lasting() && !ResolveError::Network.lasting() && !ResolveError::BotCheck.lasting());
    }
}
