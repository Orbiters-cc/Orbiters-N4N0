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

/// Words of yt-dlp's own messages: of a line no kind is known for, only these are said ([`Reason`]). None is a name or a title's alone.
#[rustfmt::skip]
const MESSAGE_WORDS: [&str; 62] = [
    "errno", "traceback", "unexpected", "failed", "unable", "cannot", "invalid", "missing", "unsupported", "refused", "denied", "expired",
    "login", "password", "cookies", "token", "account", "sign", "captcha", "blocked", "forbidden", "unavailable", "removed", "terminated",
    "copyright", "drm", "protected", "payment", "purchase", "rental", "live", "stream", "ended", "offline", "processing", "playlist", "empty",
    "webpage", "player", "response", "signature", "nsig", "challenge", "solver", "javascript", "runtime", "deno", "plugin", "extractor",
    "ffmpeg", "proxy", "ssl", "certificate", "handshake", "permission", "directory", "disk", "space", "memory", "cache", "assertion", "keyerror",
];

/// Why no stream was found, for the log: its kind and, for one with no kind of its own, which of yt-dlp's words its line has and its error
/// number. Never the line, which may have the title, the address or the id.
struct Reason<'a>(&'a ResolveError);

impl std::fmt::Display for Reason<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0.kind())?;
        let ResolveError::Other(line) = self.0 else { return Ok(()) };
        let line = line.to_ascii_lowercase();
        if self.0.kind() == "other" {
            let said: Vec<&str> = line.split(|c: char| !c.is_ascii_alphanumeric()).collect();
            MESSAGE_WORDS.iter().filter(|w| said.contains(w)).try_for_each(|w| write!(f, " {w}"))?;
        }
        for before in ["http error ", "errno ", "exit code "] { // i18n: not shown (words looked for in what yt-dlp says)
            let number = line.split_once(before).map(|(_, after)| after.chars().take_while(char::is_ascii_digit).take(5).collect::<String>());
            if let Some(number) = number.filter(|n| !n.is_empty()) {
                write!(f, ", {before}{number}")?;
            }
        }
        Ok(())
    }
}

impl orbiters_core::app_log::Plain for Reason<'_> {
    fn plain(&self) -> String {
        self.to_string()
    }
}

/// Whether `id` is a YouTube video id (11 characters of `[A-Za-z0-9_-]`).
pub fn is_video_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// The web clients' answer costs YouTube's JavaScript challenge: about 9 s with Deno, 15-25 s with QuickJS (batch 1214). No
/// client answers faster with a stream this computer may fetch: YouTube's VR app's (`android_vr`, 4 s, no challenge)
/// gives addresses that answer 403 to anyone but that app, yt-dlp included (December 2026).
///
/// One search answers every size (batch 1230): yt-dlp lists all the streams (`-J`) and [`Answer::pick`] chooses the one
/// its `-f` selector chose, so the owner's 720p, a viewer's 360p and the quality picker's sizes come from one search.
/// yt-dlp keeps what it learnt of YouTube's player in `cache` (and, with [`PLUGIN`], Deno's prepared copy of it), so the
/// challenge is set up once per YouTube player version instead of once per video. The address comes last, on standard
/// input (`--batch-file -`), so that the program can be started before it is known ([`warm`]).
pub fn arguments(deno: &Path, cache: &Path, plugins: &Path) -> Vec<String> {
    vec![
        "--ignore-config".into(),
        "--no-warnings".into(),
        "--no-playlist".into(),
        "--cache-dir".into(),
        cache.display().to_string(),
        "--no-plugin-dirs".into(),
        "--plugin-dirs".into(),
        plugins.display().to_string(),
        "--no-progress".into(),
        "--encoding".into(),
        "utf-8".into(),
        "--js-runtimes".into(),
        format!("deno:{}", deno.display()),
        "--extractor-args".into(),
        "youtube:player_client=default,web_embedded".into(),
        "--dump-single-json".into(),
        "--batch-file".into(),
        "-".into(),
    ]
}

/// The address yt-dlp is given for `video_id` (on its standard input: nothing in it is ever read as an option).
pub fn watch_address(video_id: &str) -> String {
    format!("https://www.youtube.com/watch?v={video_id}")
}

/// A yt-dlp plugin of ours: it turns on yt-dlp's own cache of Deno's prepared player (off in yt-dlp 2026.12.12 because the
/// files are large and yt-dlp does not rotate them: [`prune`] does). Without it each video costs Deno about 0.3 to 1.2 s more.
pub const PLUGIN: &str = include_str!("yt_dlp_player_cache.py");

/// One stream a video offers: picture and sound together, as the player plays it.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Offer {
    pub format_id: String,
    pub url: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// yt-dlp's `mp4` (preferred by the selector, as VRChat's players prefer it).
    pub mp4: bool,
}

/// Everything one search found about a video: its streams worst first (yt-dlp's own order), its title and length.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Answer {
    pub video_id: String,
    pub title: String,
    pub live: bool,
    pub duration_s: Option<f64>,
    /// The earliest any of its addresses stops working (unix seconds).
    pub expires_unix: Option<u64>,
    pub offers: Vec<Offer>,
}

/// The lowest size offered in the quality picker; below it a stream is a thumbnail's size.
pub const LOWEST_OFFERED: u32 = 144;

impl Answer {
    /// The stream `(mp4/best)[height<=?H][height>=?64][width>=?64]{viewer}[vcodec!^=av01][vcodec!~='(vp9|vp09)']` chooses
    /// (the codec filters were applied when the answer was read): the best `mp4` that fits, else the best that fits,
    /// streamed (HLS) before a progressive file.
    /// `viewer` adds `[width<=?640][fps<=?30]` (a video of someone near).
    pub fn pick(&self, max_height: u32, viewer: bool) -> Option<Resolved> {
        let fits = |o: &&Offer| {
            (o.height == 0 || o.height <= max_height) && (!viewer || ((o.width == 0 || o.width <= 640) && (o.fps == 0.0 || o.fps <= 30.0)))
        };
        // A progressive `videoplayback` file (YouTube's format 18) comes last: Media Foundation's range requests on it were
        // refused or stalled on every viewer press measured on main (batch 1230 baseline, 10 of 10), while the HLS stream
        // of the same size plays at once.
        let streamed = |o: &&Offer| !o.url.contains("/videoplayback");
        let offer = self
            .offers
            .iter()
            .filter(|o| o.mp4)
            .filter(fits)
            .filter(streamed)
            .next_back()
            .or_else(|| self.offers.iter().filter(fits).filter(streamed).next_back())
            .or_else(|| self.offers.iter().filter(|o| o.mp4).filter(fits).next_back())
            .or_else(|| self.offers.iter().filter(fits).next_back())?;
        Some(Resolved {
            video_id: self.video_id.clone(),
            url: offer.url.clone(),
            format_id: offer.format_id.clone(),
            width: offer.width,
            height: offer.height,
            fps: offer.fps,
            live: self.live,
            duration_s: self.duration_s,
            title: self.title.clone(),
            expires_unix: expiry(&offer.url),
        })
    }

    /// The sizes the quality picker offers: every height a stream has, tallest first.
    pub fn heights(&self) -> Vec<u32> {
        let mut heights: Vec<u32> = self.offers.iter().map(|o| o.height).filter(|h| *h >= LOWEST_OFFERED).collect();
        heights.sort_unstable_by(|a, b| b.cmp(a));
        heights.dedup();
        heights
    }
}

/// Reads yt-dlp's `-J` answer: the streams with picture and sound the player can decode, in yt-dlp's order.
pub fn parse_json(video_id: &str, stdout: &str) -> Option<Answer> {
    let info: serde_json::Value = serde_json::from_str(stdout.trim()).ok()?;
    let text = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string();
    let number = |v: &serde_json::Value, k: &str| v.get(k).and_then(serde_json::Value::as_f64);
    let mut offers = Vec::new();
    for f in info.get("formats")?.as_array()? {
        let (vcodec, acodec, url) = (text(f, "vcodec"), text(f, "acodec"), text(f, "url"));
        let none = |c: &str| c.is_empty() || c == "none";
        if none(&vcodec) || none(&acodec) || !url.starts_with("https://") {
            continue;
        }
        #[cfg(target_os = "macos")]
        if !orbiters_video::stream::playable_format(&text(f, "ext"), &vcodec, &acodec) {
            continue;
        }
        if vcodec.starts_with("av01") || vcodec.contains("vp9") || vcodec.contains("vp09") {
            continue;
        }
        let (width, height) = (number(f, "width").unwrap_or(0.0) as u32, number(f, "height").unwrap_or(0.0) as u32);
        if (height != 0 && height < 64) || (width != 0 && width < 64) {
            continue;
        }
        offers.push(Offer { format_id: text(f, "format_id"), url, width, height, fps: number(f, "fps").unwrap_or(0.0), mp4: text(f, "ext") == "mp4" });
    }
    if offers.is_empty() {
        return None;
    }
    let expires_unix = offers.iter().filter_map(|o| expiry(&o.url)).min();
    Some(Answer {
        video_id: video_id.into(),
        title: text(&info, "title"),
        live: info.get("is_live").and_then(serde_json::Value::as_bool).unwrap_or(false),
        duration_s: number(&info, "duration").filter(|d| *d > 0.0),
        expires_unix,
        offers,
    })
}

/// Why [`parse_json`] found nothing to play in an answer yt-dlp gave as a success.
fn unread(stdout: &str) -> &'static str {
    let Ok(info) = serde_json::from_str::<serde_json::Value>(stdout.trim()) else {
        return if stdout.trim().is_empty() { "parse: empty answer" } else { "parse: not json" }; // i18n: not shown (diagnostics)
    };
    let formats = info.get("formats").and_then(|f| f.as_array()).map_or(&[][..], Vec::as_slice);
    let has = |f: &serde_json::Value, k: &str| f.get(k).and_then(|c| c.as_str()).is_some_and(|c| !c.is_empty() && c != "none");
    if formats.is_empty() {
        "no stream: no formats at all" // i18n: not shown (diagnostics)
    } else if !formats.iter().any(|f| has(f, "vcodec") && has(f, "acodec")) {
        "no stream: picture and sound only apart" // i18n: not shown (diagnostics)
    } else {
        "no stream: none this player decodes" // i18n: not shown (diagnostics)
    }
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
/// A kept answer is used while its addresses still have this long to live (a video played from it must not expire).
const MARGIN_S: u64 = 30 * 60;
/// At most this many answers are kept on disk (the newest).
const KEPT_ON_DISK: usize = 200;

enum Entry {
    Running,
    Done(Result<Answer, ResolveError>, Instant),
}

struct Cache {
    entries: Mutex<HashMap<String, Entry>>,
    changed: Condvar,
    /// Where answers are kept between runs and shared by the window, the overlay and a viewer (`None` in tests).
    disk: Option<std::path::PathBuf>,
}

fn cache() -> &'static Cache {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    // The disk cache contains the filtered offers, without the codecs.
    let file = if cfg!(target_os = "macos") { "answers-avplayer-v1.json" } else { "answers.json" };
    CACHE.get_or_init(|| Cache { entries: Mutex::new(HashMap::new()), changed: Condvar::new(), disk: (!cfg!(test)).then(|| super::tools::root().join(file)) })
}

/// Look up addresses only. Never fetch tools, open a decoder, request
/// media samples, announce a broadcast or write history before Play.
/// Use the same single-flight cache as a press, including expiry checks.
pub fn prepare_results(ids: &[String]) {
    if cfg!(test) || !super::SUPPORTED { return; }
    warm();
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let Ok(mut slot) = LAST.try_lock() else { return };
    if slot.is_some_and(|at| at.elapsed() < TIMEOUT) { return; }
    let ids = candidates(ids);
    if ids.is_empty() { return; }
    *slot = Some(Instant::now());
    for id in ids {
        let _ = std::thread::Builder::new().name("hand-player-address".into()).spawn(move || {
            if let Some(tools) = super::tools::installed() {
                let _ = cached(cache(), &id, false, || run_with(&id, tools));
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

/// Whether a kept answer still holds: its addresses live long enough (their own `expire`), a failure only if lasting.
fn still_good(result: &Result<Answer, ResolveError>, at: Instant) -> bool {
    match result {
        Ok(a) => fresh_enough(a, unix_now()) && at.elapsed() < Duration::from_secs(5 * 3600),
        Err(e) => e.lasting() && at.elapsed() < KEEP_FAILURE,
    }
}

fn fresh_enough(answer: &Answer, now_unix: u64) -> bool {
    answer.expires_unix.is_none_or(|e| e > now_unix + MARGIN_S)
}

/// Everything one search says of `video_id` (kept, or asked). Blocking (seconds): call it from a worker.
pub fn answer(video_id: &str, fresh: bool) -> Result<Answer, ResolveError> {
    if !is_video_id(video_id) {
        return Err(ResolveError::NotAVideo);
    }
    cached(cache(), video_id, fresh, || {
        let tools = super::tools::ensure().map_err(ResolveError::Tools)?;
        run_with(video_id, tools)
    })
}

fn cached(cache: &Cache, video_id: &str, fresh: bool, run: impl FnOnce() -> Result<Answer, ResolveError>) -> Result<Answer, ResolveError> {
    let key = video_id.to_string();
    {
        let mut entries = cache.entries.locked();
        loop {
            match entries.get(&key) {
                Some(Entry::Running) => entries = cache.changed.wait_locked(entries),
                Some(Entry::Done(result, at)) if !fresh && still_good(result, *at) => return result.clone(),
                _ => break,
            }
        }
        // Another of our processes (the window, the overlay) may have asked already: its answer is on disk.
        if !fresh {
            if let Some(answer) = cache.disk.as_deref().and_then(|disk| on_disk(disk, video_id)) {
                entries.insert(key, Entry::Done(Ok(answer.clone()), Instant::now()));
                return Ok(answer);
            }
        }
        entries.insert(key.clone(), Entry::Running);
    }
    let result = run();
    match &result {
        Err(e) => {
            let reason = Reason(e);
            // (YouTube asking this computer to sign in is its own choice for a while; the player says so and what to do.)
            if e.expected_video_state() || *e == ResolveError::BotCheck || matches!(e, ResolveError::Tools(why) if why == super::tools::STOPPED) {
                log_info!("[hand player] no stream ({reason})", reason = reason); // i18n: not shown (log)
            } else {
                log_warn!("[hand player] no stream ({reason})", reason = reason); // i18n: not shown (log)
            }
        }
        Ok(answer) => {
            if let Some(disk) = cache.disk.as_deref() {
                keep_on_disk(disk, answer);
            }
        }
    }
    cache.entries.locked().insert(key, Entry::Done(result.clone(), Instant::now()));
    cache.changed.notify_all();
    result
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Kept {
    answers: Vec<Answer>,
}

fn read_kept(disk: &Path) -> Kept {
    std::fs::read(disk).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

fn on_disk(disk: &Path, video_id: &str) -> Option<Answer> {
    let now = unix_now();
    read_kept(disk).answers.into_iter().find(|a| a.video_id == video_id && fresh_enough(a, now))
}

/// Keeps `answer` beside the others still good (written whole to a new file, then moved over the old one, so that two
/// processes writing at once leave one whole file). An answer asked again (its address stopped working) replaces the old.
fn keep_on_disk(disk: &Path, answer: &Answer) {
    let now = unix_now();
    let mut kept = read_kept(disk);
    kept.answers.retain(|a| a.video_id != answer.video_id && fresh_enough(a, now));
    kept.answers.push(answer.clone());
    if kept.answers.len() > KEPT_ON_DISK {
        let extra = kept.answers.len() - KEPT_ON_DISK;
        kept.answers.drain(..extra);
    }
    let Ok(bytes) = serde_json::to_vec(&kept) else { return };
    if let Some(folder) = disk.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let staging = disk.with_extension(format!("{}.tmp", std::process::id()));
    if std::fs::write(&staging, bytes).is_ok() && std::fs::rename(&staging, disk).is_err() {
        let _ = std::fs::remove_file(&staging);
    }
}

/// yt-dlp's own cache and our plugin, beside the programs.
fn folders(tools: &super::tools::Installed) -> (std::path::PathBuf, std::path::PathBuf) {
    let root = tools.yt_dlp.parent().and_then(Path::parent).and_then(Path::parent).map_or_else(super::tools::root, Path::to_path_buf);
    (root.join("yt-dlp-cache"), root.join("yt-dlp-plugins"))
}

/// Writes our plugin where yt-dlp looks (`--plugin-dirs <folder>`: a package folder holding `yt_dlp_plugins`).
fn ready_plugin(plugins: &Path) {
    let file = plugins.join("orbiters").join("yt_dlp_plugins").join("extractor").join("orbiters_player_cache.py");
    if std::fs::read_to_string(&file).is_ok_and(|now| now == PLUGIN) {
        return;
    }
    if let Some(folder) = file.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let _ = std::fs::write(&file, PLUGIN);
}

/// yt-dlp keeps one prepared player per YouTube player version and never removes old ones (a few MB each): the newest
/// four stay.
fn prune(cache: &Path) {
    let Ok(entries) = std::fs::read_dir(cache.join("challenge-solver")) else { return };
    let mut files: Vec<(SystemTime, std::path::PathBuf)> = entries.flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    if files.len() <= 4 {
        return;
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, path) in files.into_iter().skip(4) {
        let _ = std::fs::remove_file(path);
    }
}

/// A yt-dlp started before its address was known: Python and yt-dlp loaded (about 0.5 to 1 s), waiting on its standard
/// input. It asks nothing of anyone until it is given an address.
struct Waiting {
    child: std::process::Child,
    started: Instant,
}

/// A waiting yt-dlp that was not used within this long is stopped (it holds about 40 MB).
const WAITS_AT_MOST: Duration = Duration::from_secs(180);

fn waiting() -> &'static Mutex<Option<Waiting>> {
    static WAITING: Mutex<Option<Waiting>> = Mutex::new(None);
    &WAITING
}

fn spawn(tools: &super::tools::Installed) -> std::io::Result<std::process::Child> {
    let (cache, plugins) = folders(tools);
    ready_plugin(&plugins);
    let mut command = Command::new(&tools.yt_dlp);
    command
        .args(arguments(&tools.deno, &cache, &plugins))
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUTF8", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(target_os = "macos")]
    command.env("DENO_DIR", cache.join("deno")).env("DENO_NO_UPDATE_CHECK", "1");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    // (somebody waits for the video: not for long)
    crate::children::start_new(&mut command, Duration::from_secs(3))
}

/// Starts a yt-dlp that waits for its address, if none waits already (the programs must be in place: nothing is fetched).
/// Called when a list of videos shows and after each search, so that the next press skips the program's start.
pub fn warm() {
    if cfg!(test) || !super::SUPPORTED { return; }
    let Some(tools) = super::tools::installed() else { return };
    let mut slot = waiting().locked();
    if let Some(w) = slot.as_mut() {
        if w.started.elapsed() < WAITS_AT_MOST && matches!(w.child.try_wait(), Ok(None)) {
            return;
        }
        let _ = w.child.kill();
        let _ = w.child.wait();
        *slot = None;
    }
    if let Ok(child) = spawn(&tools) {
        let pid = child.id();
        *slot = Some(Waiting { child, started: Instant::now() });
        // Stopped once it has waited too long, unless it was taken meanwhile.
        let _ = std::thread::Builder::new().name("hand-player-waiting".into()).spawn(move || {
            std::thread::sleep(WAITS_AT_MOST);
            let mut slot = waiting().locked();
            if slot.as_ref().is_some_and(|w| w.child.id() == pid) {
                if let Some(mut w) = slot.take() {
                    let _ = w.child.kill();
                    let _ = w.child.wait();
                }
            }
        });
    }
}

/// A waiting yt-dlp still fit to use, else a new one.
fn take_or_spawn(tools: &super::tools::Installed) -> std::io::Result<(std::process::Child, bool)> {
    if let Some(mut w) = waiting().locked().take() {
        if w.started.elapsed() < WAITS_AT_MOST && matches!(w.child.try_wait(), Ok(None)) {
            return Ok((w.child, true));
        }
        let _ = w.child.kill();
        let _ = w.child.wait();
    }
    Ok((spawn(tools)?, false))
}

fn run_with(video_id: &str, tools: super::tools::Installed) -> Result<Answer, ResolveError> {
    let started = Instant::now();
    let (mut child, was_waiting) = take_or_spawn(&tools).map_err(|e| ResolveError::Tools(e.to_string()))?;
    {
        use std::io::Write;
        let mut input = child.stdin.take().expect("piped stdin");
        let given = writeln!(input, "{}", watch_address(video_id));
        drop(input);
        if let Err(e) = given {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ResolveError::Tools(e.to_string()));
        }
    }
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
    // The next press finds a yt-dlp waiting: started only now, as a second Python starting beside this search slowed it.
    let _ = std::thread::Builder::new().name("hand-player-warm".into()).spawn(warm);
    let stdout = String::from_utf8_lossy(&stdout);
    let stderr = String::from_utf8_lossy(&stderr);
    log_info!("[hand player] {video_id}: yt-dlp answered in {ms} ms{waited}", video_id = video_id, ms = started.elapsed().as_millis(), waited = if was_waiting { " (started ahead)" } else { "" }); // i18n: not shown (log)
    let (cache_folder, _) = folders(&tools);
    prune(&cache_folder);
    if started.elapsed() >= TIMEOUT {
        return Err(ResolveError::Network);
    }
    match parse_json(video_id, &stdout) {
        Some(answer) if status.success() => Ok(answer),
        None if status.success() => Err(ResolveError::Other(unread(&stdout).into())),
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

    /// A video's streams as yt-dlp lists them (`-J`), worst first: sound alone, picture alone, AV1 and VP9 (left out), the
    /// HLS streams with picture and sound, the 360p MP4, and 60 fps ones.
    pub(super) fn listing(id: &str) -> String {
        let f = |id: &str, ext: &str, w: u32, h: u32, fps: f64, v: &str, a: &str, url: &str| {
            format!(r#"{{"format_id":"{id}","ext":"{ext}","width":{w},"height":{h},"fps":{fps},"vcodec":"{v}","acodec":"{a}","url":"{url}"}}"#)
        };
        let hls = |itag: u32| format!("https://manifest.googlevideo.com/api/manifest/hls_playlist/expire/4102444800/ei/x/itag/{itag}/index.m3u8");
        let formats = [
            f("139", "m4a", 0, 0, 0.0, "none", "mp4a.40.5", "https://rr1.googlevideo.com/videoplayback?expire=4102444800&itag=139"),
            f("160", "mp4", 256, 144, 30.0, "avc1.4d400c", "none", "https://rr1.googlevideo.com/videoplayback?expire=4102444800&itag=160"),
            f("91", "mp4", 256, 144, 30.0, "avc1.4D400C", "mp4a.40.5", &hls(91)),
            f("92", "mp4", 426, 240, 30.0, "avc1.4D4015", "mp4a.40.5", &hls(92)),
            f("93", "mp4", 640, 360, 30.0, "avc1.4D401E", "mp4a.40.2", &hls(93)),
            f("18", "mp4", 640, 360, 30.0, "avc1.42001E", "mp4a.40.2", "https://rr1.googlevideo.com/videoplayback?expire=4102445000&itag=18"),
            f("94", "mp4", 854, 480, 30.0, "avc1.4D401E", "mp4a.40.2", &hls(94)),
            f("95", "mp4", 1280, 720, 30.0, "avc1.4D401F", "mp4a.40.2", &hls(95)),
            f("300", "mp4", 1280, 720, 60.0, "avc1.4D4020", "mp4a.40.2", &hls(300)),
            f("398", "mp4", 1280, 720, 60.0, "av01.0.05M.08", "mp4a.40.2", "https://rr1.googlevideo.com/videoplayback?expire=4102444800&itag=398"),
            f("96", "mp4", 1920, 1080, 30.0, "avc1.640028", "mp4a.40.2", &hls(96)),
            f("301", "mp4", 1920, 1080, 60.0, "avc1.64002A", "mp4a.40.2", &hls(301)),
            f("616", "mp4", 1920, 1080, 60.0, "vp09.00.40.08", "mp4a.40.2", &hls(616)),
        ];
        format!(r#"{{"id":"{id}","title":"Big Buck Bunny | 60fps","is_live":false,"duration":635,"formats":[{}]}}"#, formats.join(","))
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn only_avplayer_streams_reach_auto_and_the_picker() {
        let listing = r#"{"formats":[
            {"ext":"mp4","url":"https://example.test/ok.mp4","vcodec":"avc1.42001e","acodec":"mp4a.40.2","height":360},
            {"ext":"webm","url":"https://example.test/b.webm","vcodec":"vp8","acodec":"opus","height":480},
            {"ext":"mp4","url":"https://example.test/c.mp4","vcodec":"avc1","acodec":"opus","height":720},
            {"ext":"mp4","url":"https://example.test/d.mp4","vcodec":"av01","acodec":"mp4a.40.2","height":1080},
            {"ext":"webm","url":"https://example.test/e.webm","vcodec":"vp09","acodec":"opus","height":2160}
        ]}"#;
        let answer = parse_json("aqz-KE-bpKQ", listing).unwrap();
        assert_eq!(answer.heights(), [360]);
        assert_eq!(answer.pick(720, false).unwrap().height, 360);
    }

    #[test]
    fn one_search_answers_every_size_as_yt_dlp_s_selector_would() {
        let answer = parse_json("aqz-KE-bpKQ", &listing("aqz-KE-bpKQ")).unwrap();
        assert_eq!((answer.title.as_str(), answer.duration_s, answer.live), ("Big Buck Bunny | 60fps", Some(635.0), false));
        // Sound alone, picture alone, AV1 and VP9 are never played.
        assert!(answer.offers.iter().all(|o| !["139", "160", "398", "616"].contains(&o.format_id.as_str())));
        // The owner's 720p: the best that fits (60 fps), as `-f (mp4/best)[height<=?720]…` chose it (batch 1230 log).
        let mine = answer.pick(super::super::MAX_HEIGHT, false).unwrap();
        assert_eq!((mine.format_id.as_str(), mine.width, mine.height, mine.fps), ("300", 1280, 720, 60.0));
        assert_eq!(mine.expires_unix, Some(4102444800));
        // Someone near: at most 360 lines, 640 wide and 30 fps.
        let viewer = answer.pick(super::super::VIEWER_HEIGHT, true).unwrap();
        assert_eq!(viewer.format_id, "93", "the HLS stream, never the progressive file Media Foundation was refused");
        // The picker's sizes, from the same answer.
        assert_eq!(answer.heights(), [1080, 720, 480, 360, 240, 144]);
        assert_eq!(answer.pick(1080, false).unwrap().format_id, "301");
        assert_eq!(answer.pick(480, false).unwrap().format_id, "94");
        assert_eq!(answer.pick(144, false).unwrap().format_id, "91");
        // The earliest address to expire says when the answer stops being good.
        assert_eq!(answer.expires_unix, Some(4102444800));
        assert!(parse_json("x", "WARNING: something").is_none());
        assert!(parse_json("x", r#"{"formats":[]}"#).is_none());
        // Production 12-24: each of these was "parse".
        assert_eq!(unread("WARNING: something"), "parse: not json");
        assert_eq!(unread(r#"{"formats":[]}"#), "no stream: no formats at all");
        assert_eq!(unread(r#"{"formats":[{"vcodec":"avc1","acodec":"none"},{"vcodec":"none","acodec":"mp4a"}]}"#), "no stream: picture and sound only apart");
        assert_eq!(unread(r#"{"formats":[{"vcodec":"av01","acodec":"mp4a"}]}"#), "no stream: none this player decodes");
    }

    #[test]
    fn production_search_lead_shares_the_inflight_lookup() {
        // No network. A barrier holds the cold answer until the player
        // has requested the very same stream. A second resolver is a bug.
        let cache = Cache { entries: Mutex::new(HashMap::new()), changed: Condvar::new(), disk: None };
        let ids = ["invalid", "aaaaaaaaaaa", "aaaaaaaaaaa", "bbbbbbbbbbb", "ccccccccccc"].map(String::from);
        let prepare = candidates(&ids);
        assert_eq!(prepare, ["aaaaaaaaaaa", "bbbbbbbbbbb"]);
        for id in &prepare {
            let (started, wait) = std::sync::mpsc::channel();
            let (send, finish) = std::sync::mpsc::channel();
            std::thread::scope(|scope| {
                let answer = parse_json(id, &listing(id)).unwrap();
                let key = &cache;
                let wanted = answer.clone();
                let worker = scope.spawn(move || cached(key, id, false, || {
                    started.send(()).unwrap();
                    finish.recv().unwrap();
                    Ok(wanted)
                }));
                wait.recv().unwrap();
                let press = scope.spawn(|| cached(key, id, false, || panic!("duplicate extraction")));
                send.send(()).unwrap();
                assert_eq!(press.join().unwrap().unwrap(), answer);
                assert_eq!(worker.join().unwrap().unwrap(), answer);
                // Both sizes from the one answer: a viewer's 360p asks nothing more.
                assert_eq!(cached(key, id, false, || panic!("cache miss")), Ok(answer));
                assert_eq!(cached(key, id, true, || Err(ResolveError::Network)), Err(ResolveError::Network));
            });
        }
    }

    #[test]
    fn an_answer_is_kept_on_disk_for_the_other_processes_until_its_addresses_near_their_expiry() {
        let dir = std::env::temp_dir().join(format!("orbiters-answers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let disk = dir.join("answers.json");
        let mut answer = parse_json("aqz-KE-bpKQ", &listing("aqz-KE-bpKQ")).unwrap();
        answer.expires_unix = Some(unix_now() + 6 * 3600);
        keep_on_disk(&disk, &answer);
        // Another process (a new cache) finds it there and asks nobody.
        let other = Cache { entries: Mutex::new(HashMap::new()), changed: Condvar::new(), disk: Some(disk.clone()) };
        assert_eq!(cached(&other, "aqz-KE-bpKQ", false, || panic!("searched again")), Ok(answer.clone()));
        // Within 30 minutes of its expiry it is asked again, and the new answer replaces it.
        let mut stale = answer.clone();
        stale.expires_unix = Some(unix_now() + 10 * 60);
        keep_on_disk(&disk, &stale);
        assert!(on_disk(&disk, "aqz-KE-bpKQ").is_none());
        let third = Cache { entries: Mutex::new(HashMap::new()), changed: Condvar::new(), disk: Some(disk.clone()) };
        assert_eq!(cached(&third, "aqz-KE-bpKQ", false, || Ok(answer.clone())), Ok(answer.clone()));
        assert_eq!(read_kept(&disk).answers.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_youtube_video_ids_are_asked_for() {
        assert!(is_video_id("aqz-KE-bpKQ"));
        assert!(is_video_id("jNQXAC9IVRw"));
        assert!(!is_video_id("aqz-KE-bpK"));
        assert!(!is_video_id("aqz KE-bpKQ"));
        assert!(!is_video_id("--exec=calc"));
        assert_eq!(answer("not a video", false), Err(ResolveError::NotAVideo));
    }

    #[test]
    fn the_arguments_list_every_stream_keep_yt_dlp_s_cache_and_take_the_address_on_standard_input() {
        let args = arguments(Path::new("C:/tools/deno.exe"), Path::new("C:/tools/yt-dlp-cache"), Path::new("C:/tools/yt-dlp-plugins"));
        let joined = args.join(" ");
        assert!(joined.contains("deno:C:/tools/deno.exe"));
        assert!(joined.contains("youtube:player_client=default,web_embedded"));
        assert!(args.contains(&"--ignore-config".to_string()), "a user's own yt-dlp configuration never changes ours");
        assert!(!args.contains(&"--no-cache-dir".to_string()) && joined.contains("--cache-dir C:/tools/yt-dlp-cache"));
        assert!(joined.contains("--no-plugin-dirs --plugin-dirs C:/tools/yt-dlp-plugins"), "only our plugin folder: none of the person's own plugins");
        assert!(args.contains(&"--dump-single-json".to_string()));
        // The address is read from standard input: nothing in it is ever read as an option.
        assert_eq!(&args[args.len() - 2..], ["--batch-file", "-"]);
        assert_eq!(watch_address("aqz-KE-bpKQ"), "https://www.youtube.com/watch?v=aqz-KE-bpKQ");
        assert!(PLUGIN.contains("_ENABLE_PREPROCESSED_PLAYER_CACHE = True"));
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
        // 59614: "other" says which of yt-dlp's words the line had, and its number; nothing else of the line.
        let other = ResolveError::Other("ERROR: [youtube] aqz-KE-bpKQ: My Holiday Film: Signature solver failed: [Errno 28] https://youtube.com/watch?v=aqz-KE-bpKQ".into());
        let line = SITE.words(&[("reason", Reason(&other).plain())]);
        assert!(line.ends_with("no stream (other errno failed signature solver, errno 28)"), "{line}");
    }
}
