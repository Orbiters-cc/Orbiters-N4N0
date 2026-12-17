//! A YouTube video to the address of a stream Media Foundation plays, found the way VRChat's world players find theirs:
//! with yt-dlp, asking for an MP4 picture with sound in one stream (`(mp4/best)[height<=?H]`, as VRChat's AVPro players
//! ask). Two additions keep it working where VRChat's own copy of yt-dlp currently fails on YouTube (notes-player-tech
//! A.1): Deno answers YouTube's JavaScript challenge, and the `web_embedded` client adds the H.264 + AAC HLS streams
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
use std::sync::{Condvar, Mutex, OnceLock};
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

    /// Whether this error is an expected per-video state (unavailable/private/restricted/not yet live)
    /// rather than a tool, network, or extractor failure.
    pub fn expected_video_state(&self) -> bool {
        matches!(
            self,
            Self::NotAVideo
                | Self::Private
                | Self::AgeRestricted
                | Self::Region
                | Self::Removed
                | Self::MembersOnly
                | Self::NotYet
        )
    }

    /// Bounded static diagnostic token for logging (never includes URLs, video IDs, or arbitrary yt-dlp text).
    pub fn kind(&self) -> &'static str {
        match self {
            Self::NotAVideo => "invalid_video_id",
            Self::Private => "private",
            Self::AgeRestricted => "age_restricted",
            Self::Region => "region",
            Self::Removed => "removed",
            Self::MembersOnly => "members_only",
            Self::NotYet => "premiere_not_started",
            Self::BotCheck => "bot_check",
            Self::Network => "network",
            Self::Tools(detail) => {
                let d = detail.to_ascii_lowercase();
                if d.contains("not found") || d.contains("os error 2") || d.contains("os error 3") {
                    "tools_missing_binary"
                } else if d.contains("os error 5") || d.contains("os error 4551") || d.contains("access is denied") || d.contains("application control") {
                    "tools_access_denied"
                } else if d.contains("os error") || d.contains("spawn") || d.contains("pipe") {
                    "tools_spawn_io"
                } else if d.contains("timeout") || d.contains("timed out") || d.contains("dns") || d.contains("connect") || d.contains("http") || d.contains("tls") {
                    "tools_download"
                } else if d.contains("sha") || d.contains("hash") || d.contains("checksum") || d.contains("zip") || d.contains("extract") {
                    "tools_verify"
                } else {
                    "tools_other"
                }
            }
            Self::Other(detail) => {
                let d = detail.to_ascii_lowercase();
                if d.is_empty() {
                    "empty_output"
                } else if d.contains("requested format is not available") || d.contains("no video formats") || d.contains("format") {
                    "no_format"
                } else if d.contains("unsupported url") || d.contains("unable to extract") {
                    "extract_failed"
                } else if d.contains("http error 429") || d.contains("too many requests") {
                    "rate_limited"
                } else if d.contains("http error 403") || d.contains("403: forbidden") {
                    "http_403"
                } else if d.contains("http error 404") {
                    "http_404"
                } else if d.contains("http error 5") {
                    "http_5xx"
                } else if d.contains("timeout") || d.contains("timed out") {
                    "timeout"
                } else if d.contains("parse") || d.contains("json") {
                    "parse"
                } else if d.contains("exit code") {
                    "exit_code"
                } else {
                    "other"
                }
            }
        }
    }
}

/// Whether `id` is a YouTube video id (11 characters of `[A-Za-z0-9_-]`).
pub fn is_video_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// The web clients' answer costs YouTube's JavaScript challenge: about 9 s with Deno, 15-25 s with QuickJS (batch 1214). No
/// client answers faster with a stream this computer may fetch: YouTube's VR app's (`android_vr`, 4 s, no challenge)
/// gives addresses that answer 403 to anyone but that app, yt-dlp included (December 2026).
/// The arguments given to yt-dlp for `video_id`, at most `max_height` lines tall.
pub fn arguments(video_id: &str, deno: &Path, max_height: u32) -> Vec<String> {
    let viewer = if max_height == super::VIEWER_HEIGHT { "[width<=?640][fps<=?30]" } else { "" };
    vec![
        "--ignore-config".into(),
        "--no-warnings".into(),
        "--no-playlist".into(),
        "--no-cache-dir".into(),
        "--no-progress".into(),
        "--encoding".into(),
        "utf-8".into(),
        "--js-runtimes".into(),
        format!("deno:{}", deno.display()),
        "--extractor-args".into(),
        "youtube:player_client=default,web_embedded".into(),
        "-f".into(),
        format!("(mp4/best)[height<=?{max_height}][height>=?64][width>=?64]{viewer}[vcodec!^=av01][vcodec!~='(vp9|vp09)']"),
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
    entries: Mutex<HashMap<(String, u32), Entry>>,
    changed: Condvar,
}

fn cache() -> &'static Cache {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    CACHE.get_or_init(|| Cache { entries: Mutex::new(HashMap::new()), changed: Condvar::new() })
}

/// Look up addresses only. Never fetch tools, open a decoder, request
/// media samples, announce a broadcast or write history before Play.
/// Use the same single-flight cache as a press, including expiry checks.
pub fn prepare_results(ids: &[String]) {
    if cfg!(test) || !super::SUPPORTED { return; }
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let Ok(mut slot) = LAST.try_lock() else { return };
    if slot.is_some_and(|at| at.elapsed() < TIMEOUT) { return; }
    let ids = candidates(ids);
    if ids.is_empty() { return; }
    *slot = Some(Instant::now());
    for id in ids {
        let _ = std::thread::Builder::new().name("hand-player-address".into()).spawn(move || {
            if let Some(tools) = super::tools::installed() {
                let _ = cached(cache(), &id, super::MAX_HEIGHT, false, || run_with(&id, super::MAX_HEIGHT, tools));
            }
        });
    }
}

// Limit speculative work to two addresses per timeout across all VR
// menus, even if a long list scrolls through dozens of result tiles.
fn candidates(ids: &[String]) -> Vec<String> {
    let mut result = Vec::new();
    for id in ids {
        if is_video_id(id) && !result.contains(id) {
            result.push(id.clone());
            if result.len() == 2 { break; }
        }
    }
    result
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
pub fn resolve(video_id: &str, max_height: u32, fresh: bool) -> Result<Resolved, ResolveError> {
    if !is_video_id(video_id) {
        return Err(ResolveError::NotAVideo);
    }
    cached(cache(), video_id, max_height, fresh, || {
        let stop = std::sync::atomic::AtomicBool::new(false);
        let tools = super::tools::ensure(&stop).map_err(ResolveError::Tools)?;
        run_with(video_id, max_height, tools)
    })
}

fn cached(cache: &Cache, video_id: &str, max_height: u32, fresh: bool,
          run: impl FnOnce() -> Result<Resolved, ResolveError>) -> Result<Resolved, ResolveError> {
    let key = (video_id.to_string(), max_height);
    {
        let mut entries = cache.entries.locked();
        loop {
            match entries.get(&key) {
                Some(Entry::Running) => entries = cache.changed.wait_locked(entries),
                Some(Entry::Done(result, at)) if !fresh && still_good(result, *at) => return result.clone(),
                _ => break,
            }
        }
        entries.insert(key.clone(), Entry::Running);
    }
    let result = run();
    if let Err(e) = &result {
        let reason = orbiters_core::app_log::Word(e.kind());
        if e.expected_video_state() {
            log_info!("[hand player] no stream ({reason})", reason = reason); // i18n: not shown (log)
        } else {
            log_warn!("[hand player] no stream ({reason})", reason = reason); // i18n: not shown (log)
        }
    }
    cache.entries.locked().insert(key, Entry::Done(result.clone(), Instant::now()));
    cache.changed.notify_all();
    result
}

fn run_with(video_id: &str, max_height: u32, tools: super::tools::Installed) -> Result<Resolved, ResolveError> {
    let mut command = Command::new(&tools.yt_dlp);
    command
        .args(arguments(video_id, &tools.deno, max_height))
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
    let mut child = command.spawn().map_err(|e| ResolveError::Tools(e.to_string()))?;
    // Keep ownership of the child until it exits. Moving it into
    // wait_with_output left the watchdog with an empty slot, so a press
    // sharing a slow lookup could wait forever. Drain both pipes in
    // parallel to avoid blocking the child on a full pipe.
    fn drain(mut pipe: impl std::io::Read) -> std::io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        pipe.read_to_end(&mut bytes)?;
        Ok(bytes)
    }
    let out = child.stdout.take().expect("piped stdout");
    let err = child.stderr.take().expect("piped stderr");
    let stdout = std::thread::spawn(move || drain(out));
    let stderr = std::thread::spawn(move || drain(err));
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < TIMEOUT => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ResolveError::Network);
            }
        }
    };
    let join = |reader: std::thread::JoinHandle<std::io::Result<Vec<u8>>>| {
        reader.join().map_err(|_| ResolveError::Network)?.map_err(|e| ResolveError::Tools(e.to_string()))
    };
    let (stdout, stderr) = (join(stdout)?, join(stderr)?);
    let stdout = String::from_utf8_lossy(&stdout);
    let stderr = String::from_utf8_lossy(&stderr);
    log_info!("[hand player] {video_id}: yt-dlp answered in {ms} ms", video_id = video_id, ms = started.elapsed().as_millis()); // i18n: not shown (log)
    if started.elapsed() >= TIMEOUT {
        return Err(ResolveError::Network);
    }
    match parse(video_id, &stdout) {
        Some(resolved) if status.success() => Ok(resolved),
        None if status.success() => Err(ResolveError::Other("parse: unparseable yt-dlp output".into())), // i18n: not shown (diagnostics)
        _ => {
            if stderr.trim().is_empty() {
                Err(ResolveError::Other(format!("exit code {}", status.code().unwrap_or(-1)))) // i18n: not shown (diagnostics)
            } else {
                Err(classify(&stderr))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_search_lead_shares_the_inflight_lookup() {
        // No network. A barrier holds the cold answer until the player
        // has requested the very same stream. A second resolver is a bug.
        let cache = Cache { entries: Mutex::new(HashMap::new()), changed: Condvar::new() };
        let ids = ["invalid", "aaaaaaaaaaa", "aaaaaaaaaaa", "bbbbbbbbbbb", "ccccccccccc"].map(String::from);
        let prepare = candidates(&ids);
        assert_eq!(prepare, ["aaaaaaaaaaa", "bbbbbbbbbbb"]);
        for id in &prepare {
            let (started, wait) = std::sync::mpsc::channel();
            let (send, finish) = std::sync::mpsc::channel();
            std::thread::scope(|scope| {
                let answer = parse(id, "95|1280|720|24|False|120|Title\nhttps://example.invalid/video").unwrap();
                let key = &cache;
                let wanted = answer.clone();
                let worker = scope.spawn(move || cached(key, id, 720, false, || {
                    started.send(()).unwrap();
                    finish.recv().unwrap();
                    Ok(wanted)
                }));
                wait.recv().unwrap();
                let press = scope.spawn(|| cached(key, id, 720, false, || panic!("duplicate extraction")));
                send.send(()).unwrap();
                assert_eq!(press.join().unwrap().unwrap(), answer);
                assert_eq!(worker.join().unwrap().unwrap(), answer);
                assert_eq!(cached(key, id, 720, false, || panic!("cache miss")), Ok(answer));
                assert_eq!(cached(key, id, 720, true, || Err(ResolveError::Network)), Err(ResolveError::Network));
            });
        }
    }

    #[test]
    fn only_youtube_video_ids_are_asked_for() {
        assert!(is_video_id("aqz-KE-bpKQ"));
        assert!(is_video_id("jNQXAC9IVRw"));
        assert!(!is_video_id("aqz-KE-bpK"));
        assert!(!is_video_id("aqz KE-bpKQ"));
        assert!(!is_video_id("--exec=calc"));
        assert_eq!(resolve("not a video", 720, false), Err(ResolveError::NotAVideo));
    }

    #[test]
    fn the_arguments_ask_what_vrchat_s_players_ask_plus_the_challenge_runtime() {
        let args = arguments("aqz-KE-bpKQ", Path::new("C:/tools/deno.exe"), 720);
        let joined = args.join(" ");
        assert!(joined.contains("(mp4/best)[height<=?720][height>=?64][width>=?64]"));
        assert!(joined.contains("[vcodec!^=av01]"));
        assert!(joined.contains("deno:C:/tools/deno.exe"));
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

    /// N24: every ResolveError variant maps to a bounded, non-redacted reason token; expected video states
    /// are distinguished from genuine failures so production never logs redacted `[hand player] …: no stream (…)`.
    #[test]
    fn resolve_error_kinds_are_bounded_non_redacted_and_split_expected_vs_warn() {
        use orbiters_core::app_log::{Plain, Site, Word};
        let expected = [
            (ResolveError::NotAVideo, "invalid_video_id"),
            (ResolveError::Private, "private"),
            (ResolveError::AgeRestricted, "age_restricted"),
            (ResolveError::Region, "region"),
            (ResolveError::Removed, "removed"),
            (ResolveError::MembersOnly, "members_only"),
            (ResolveError::NotYet, "premiere_not_started"),
        ];
        let failures = [
            (ResolveError::BotCheck, "bot_check"),
            (ResolveError::Network, "network"),
            (ResolveError::Tools("The system cannot find the file specified. (os error 2)".into()), "tools_missing_binary"),
            (ResolveError::Tools("Access is denied. (os error 5)".into()), "tools_access_denied"),
            (ResolveError::Tools("spawn failed: os error 193".into()), "tools_spawn_io"),
            (ResolveError::Tools("https://example.invalid/secret timed out".into()), "tools_download"),
            (ResolveError::Tools("sha256 mismatch".into()), "tools_verify"),
            (ResolveError::Tools("something unexpected".into()), "tools_other"),
            (ResolveError::Other("ERROR: Requested format is not available for https://youtube.com/watch?v=aqz-KE-bpKQ".into()), "no_format"),
            (ResolveError::Other("ERROR: Unable to extract uploader id".into()), "extract_failed"),
            (ResolveError::Other("ERROR: HTTP Error 429: Too Many Requests".into()), "rate_limited"),
            (ResolveError::Other("ERROR: HTTP Error 403: Forbidden".into()), "http_403"),
            (ResolveError::Other("parse: unparseable yt-dlp output".into()), "parse"),
            (ResolveError::Other("exit code 1".into()), "exit_code"),
            (ResolveError::Other(String::new()), "empty_output"),
            (ResolveError::Other("unclassified secret https://youtube.com/watch?v=aqz-KE-bpKQ".into()), "other"),
        ];
        static SITE: Site = Site::new("orbiters_desktop::hand_player::resolve", 242, "[hand player] no stream ({reason})");
        for (err, want) in expected {
            assert!(err.expected_video_state(), "{err:?} should be expected_video_state");
            assert_eq!(err.kind(), want);
            let line = SITE.words(&[("reason", Word(err.kind()).plain())]);
            assert!(!line.contains('…') && line.contains(want), "redacted line: {line}");
        }
        for (err, want) in failures {
            assert!(!err.expected_video_state(), "{err:?} should warn, not be expected_video_state");
            assert_eq!(err.kind(), want);
            let line = SITE.words(&[("reason", Word(err.kind()).plain())]);
            assert!(!line.contains('…') && line.contains(want), "redacted line: {line}");
            assert!(!line.contains("aqz-KE-bpKQ") && !line.contains("https://"), "leaked secret: {line}");
        }
    }
}

#[test]
fn a_nearby_video_asks_for_a_small_source_before_decoding() {
    let args = arguments("aqz-KE-bpKQ", Path::new("deno"), super::VIEWER_HEIGHT);
    assert!(args.iter().any(|a| a.contains("[height<=?360]") && a.contains("[width<=?640][fps<=?30]")));
}
