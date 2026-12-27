//! Quick video recording to `.mp4` for Orbiters - N4N0.
//!
//! On Windows, encodes H.264 + AAC into a Fragmented MP4 (`MFTranscodeContainerType_FMPEG4`) via Windows Media
//! Foundation (`windows` crate, MIT / Apache-2.0 — no GPL dependencies), preferring GPU hardware encoding (NVENC,
//! AMD AMF, Intel Quick Sync) with zero-copy D3D11 crop/scale/NV12 conversion and automatic fallback to Windows'
//! built-in H.264 software encoder.
//!
//! Frame source priority:
//! 1. VRChat's Stream Camera via Spout (`VRCSender1`), so VR recordings capture the camera's view rather than a
//!    distorted headset eye, and framing guides are never burnt into the output.
//! The recorder reads the existing camera stream without changing VRChat settings.
//!
//! File playback and editing are independent of recording support.

pub mod edit;
pub mod fmp4;
pub mod mixer;
#[cfg(any(windows, target_os = "macos", test))]
mod mic;
pub mod mp4_edit;
pub mod player;
#[cfg(any(windows, target_os = "macos", test))]
pub mod voice;
/// The hand player's engine: network streams through Media Foundation's media engine.
pub mod stream;

#[cfg(any(windows, target_os = "macos"))]
mod encoding;
#[cfg(any(windows, target_os = "macos", test))]
mod pacing;
#[cfg(target_os = "macos")]
#[path = "mac/capture.rs"]
pub mod capture;
#[cfg(target_os = "macos")]
#[path = "mac/encoder.rs"]
pub mod encoder;

#[cfg(windows)]
pub mod capture;
#[cfg(windows)]
mod cover;
#[cfg(windows)]
mod mic_file;
#[cfg(windows)]
pub mod encoder;
#[cfg(windows)]
pub mod probe;
#[cfg(target_os = "macos")]
#[path = "mac/mod.rs"]
pub mod probe;

use orbiters_core::locks::Locked as _;
use orbiters_core::video::VideoSettings;
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

/// Minimum free disk space required before starting a video recording (256 MiB).
pub const MIN_START_FREE_BYTES: u64 = 256 << 20;
/// Minimum free disk space during recording before stopping and finalizing cleanly (128 MiB).
pub const MIN_LIVE_FREE_BYTES: u64 = 128 << 20;

/// Whether the complete video feature set is supported on this platform.
pub const fn is_supported() -> bool {
    cfg!(windows)
}

pub fn can_record() -> bool {
    #[cfg(target_os = "macos")]
    return encoder::available();
    #[cfg(not(target_os = "macos"))]
    cfg!(windows)
}

pub const fn can_play() -> bool {
    cfg!(any(windows, target_os = "macos"))
}

/// Whether a trim with no crop can keep the original frames (a lossless keyframe stream copy, `VideoEditOptions::prefer_stream_copy`).
/// A whole-file remux does not imply support for lossless cuts.
pub const fn can_stream_copy() -> bool {
    cfg!(windows)
}

/// Which picture source a video recording captured.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordSource {
    Spout(String),
    Window(String),
}

/// Which picture source a recording is asked to capture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VideoTarget {
    /// VRChat's Stream Camera via Spout.
    #[default]
    SpoutCamera,
    /// VRChat's own desktop window via Windows Graphics Capture (single window client area only).
    /// Windows looks up `UnityWndClass` for `None`. On Mac pass `Some(CGWindowID as isize)` and its owner in `vrchat_pid`.
    DesktopWindow { hwnd: Option<isize> },
    /// What the player sees on a screen, N4N0's panels included: the part of VRChat's monitor that VRChat's window's client
    /// area covers (Windows only). Mac captures that window and only the panels supplied to `capture::record_with_options`. `hwnd` as above.
    DesktopScreen { hwnd: Option<isize> },
    /// What the player sees in a headset, overlays included: SteamVR's picture of the left eye (`GetMirrorTextureD3D11`),
    /// its middle at the 16:9 VRChat's own window shows.
    HeadsetEye,
}

/// Progress update emitted during recording.
#[derive(Clone, Copy, Debug)]
pub struct RecordProgress<'a> {
    pub path: &'a Path,
    pub source: &'a str,
    pub seconds: u64,
    pub no_game_sound: bool,
    /// The game is not to be seen now (its window minimized; in the headset, the dashboard, another application or a loading
    /// screen): the video is black meanwhile.
    pub picture_hidden: bool,
}

/// Why a recording ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    User,
    VrchatClosed,
    LowDisk,
    Error(String),
}

/// Configuration for one video recording session.
#[derive(Clone, Debug)]
pub struct RecordConfig {
    pub world_name: String,
    pub settings: VideoSettings,
    pub vrchat_pid: u32,
    pub spout_sender: String,
    pub mic_id: Option<String>,
    pub target: VideoTarget,
}

/// Outcome of a finished video recording.
#[derive(Clone, Debug)]
pub struct RecordResult {
    pub path: PathBuf,
    pub source: RecordSource,
    pub duration_s: f64,
    pub frames: u64,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    pub hardware_encoder: bool,
    pub audio_tracks: u32,
    pub audio_incomplete: bool,
    pub no_game_sound: bool,
    pub stopped_reason: StopReason,
    /// Some of its fragments have no start time: jumping to a point there may land off (REC-12).
    pub seek_degraded: bool,
}

/// Computes the centered letterboxed/pillarboxed destination rectangle inside `(out_w, out_h)` that
/// preserves the aspect ratio of `(src_w, src_h)` without stretching.
pub fn letterbox_rect(src_w: u32, src_h: u32, out_w: u32, out_h: u32) -> orbiters_core::video::CropRect {
    use orbiters_core::video::CropRect;
    if src_w == 0 || src_h == 0 || out_w == 0 || out_h == 0 {
        return CropRect { x: 0, y: 0, width: out_w, height: out_h };
    }
    let lhs = u64::from(src_w) * u64::from(out_h);
    let rhs = u64::from(src_h) * u64::from(out_w);
    // Exact or near-exact aspect match: fill the entire output without 1-pixel borders.
    if lhs == rhs {
        return CropRect { x: 0, y: 0, width: out_w, height: out_h };
    }
    let (w, h) = if lhs > rhs {
        // Source is wider than output -> letterbox top/bottom.
        let h = ((u64::from(out_w) * u64::from(src_h) + u64::from(src_w) / 2) / u64::from(src_w)) as u32;
        (out_w, h.clamp(2.min(out_h), out_h))
    } else {
        // Source is taller than output -> pillarbox left/right.
        let w = ((u64::from(out_h) * u64::from(src_w) + u64::from(src_h) / 2) / u64::from(src_h)) as u32;
        (w.clamp(2.min(out_w), out_w), out_h)
    };
    let (w, h) = (
        if out_w.saturating_sub(w) <= 1 { out_w } else { w },
        if out_h.saturating_sub(h) <= 1 { out_h } else { h },
    );
    // NV12 samples chroma once per 2x2 pixels. Keep both bar boundaries on that grid.
    let (w, h) = (w & !1, h & !1);
    let x = ((out_w - w) / 2) & !1;
    let y = ((out_h - h) / 2) & !1;
    CropRect { x, y, width: w, height: h }
}

/// Decoded metadata from probing an `.mp4` file.
#[derive(Clone, Debug, PartialEq)]
pub struct Mp4Info {
    pub width: u32,
    pub height: u32,
    pub duration_s: f64,
    pub video_frames: u64,
    pub has_audio: bool,
    pub audio_packets: u64,
    pub bytes: u64,
}

/// User-fixable pre-start condition (nothing was recorded or lost): reported as a helpful notice, never as
/// "Could not save video" or an error-level log line.
#[derive(Clone, Debug)]
pub struct StartConditionError(pub String);

impl std::fmt::Display for StartConditionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StartConditionError {}

/// Whether `err` is a user-fixable pre-start condition rather than a recording/save failure.
pub fn is_start_condition_error(err: &anyhow::Error) -> bool {
    err.chain().any(|c| c.is::<StartConditionError>())
}

/// The user stopped or cancelled recording before any frame was recorded (not an error).
#[derive(Clone, Copy, Debug)]
pub struct RecordingCancelledError;

impl std::fmt::Display for RecordingCancelledError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("recording cancelled before first frame") // i18n: not shown
    }
}

impl std::error::Error for RecordingCancelledError {}

/// Whether `err` indicates the recording was cleanly cancelled by the user before writing any frame.
pub fn is_cancelled_error(err: &anyhow::Error) -> bool {
    err.chain().any(|c| c.is::<RecordingCancelledError>())
}

/// Checks that `dir` (or its nearest existing ancestor if `dir` is not yet created) has at least `min_bytes` of free space.
pub fn check_disk_space_at(dir: &Path, min_bytes: u64) -> anyhow::Result<u64> {
    let mut probe = dir;
    while !probe.exists() {
        let Some(parent) = probe.parent().filter(|p| !p.as_os_str().is_empty()) else {
            break;
        };
        probe = parent;
    }
    let free = orbiters_core::disk::free_space(probe).ok_or_else(|| {
        anyhow::anyhow!("{} ({})", tr("Could not check free disk space."), dir.display())
    })?;
    if free < min_bytes {
        let need_mb = (min_bytes >> 20).max(1);
        let have_mb = free >> 20;
        return Err(anyhow::Error::new(StartConditionError(tr!(
            "Not enough free disk space to record video ({have} MB free, at least {need} MB needed).",
            have = have_mb,
            need = need_mb
        ))));
    }
    Ok(free)
}

/// Checks that `dir` has at least [`MIN_START_FREE_BYTES`] free before starting a recording.
pub fn check_disk_space(dir: &Path) -> anyhow::Result<u64> {
    check_disk_space_at(dir, MIN_START_FREE_BYTES)
}

/// File stem shared by the working file and its published MP4.
#[cfg(any(windows, target_os = "macos", test))]
fn video_base(world_name: &str) -> String {
    let stamp = orbiters_core::now_local_for_names();
    if world_name.trim().is_empty() {
        format!("VRChat {stamp}")
    } else {
        format!("{stamp} {}", orbiters_core::safe_file_name(world_name))
    }
}

/// The working file of a recording, until it is published under its own name: a recording left so (the app or the computer
/// stopped mid-way) is found again by [`recover_interrupted_recordings`].
const RECORDING_PREFIX: &str = ".orbiters-recording-";
/// The working file of an edited copy being saved: never a recording, never recovered (its source is kept).
const EDIT_PREFIX: &str = ".orbiters-edit-";

/// Only completed videos appear in the gallery.
pub fn is_finished_video(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("mp4")) && !name.starts_with(RECORDING_PREFIX) && !name.starts_with(EDIT_PREFIX)
}

/// A new recording's working file in `dir`, created so no other takes its name.
#[cfg(any(windows, test))]
fn reserve_video(dir: &Path, base: &str) -> std::io::Result<PathBuf> {
    reserve_working(dir, base, RECORDING_PREFIX)
}

/// An edited copy's working file in `dir` (REC-06: told apart from a recording's, which may be recovered).
#[cfg(any(windows, test))]
fn reserve_export(dir: &Path, base: &str) -> std::io::Result<PathBuf> {
    reserve_working(dir, base, EDIT_PREFIX)
}

#[cfg(any(windows, test))]
fn reserve_working(dir: &Path, base: &str, prefix: &str) -> std::io::Result<PathBuf> {
    for number in 1u64.. {
        let name = if number == 1 { format!("{base}.mp4") } else { format!("{base} ({number}).mp4") };
        let path = dir.join(format!("{prefix}{name}"));
        match std::fs::File::create_new(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

/// Windows MoveFileW refuses to replace an existing destination, including one created
/// after recording began. The incomplete file is recoverable if publication fails.
#[cfg(windows)]
fn publish_video(partial: &Path, base: &str) -> std::io::Result<PathBuf> {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::MoveFileW;
    let from = HSTRING::from(partial.as_os_str());
    for n in 1u64.. {
        let name = if n == 1 { format!("{base}.mp4") } else { format!("{base} ({n}).mp4") };
        let dest = partial.with_file_name(name);
        match unsafe { MoveFileW(&from, &HSTRING::from(dest.as_os_str())) } {
            Ok(()) => return Ok(dest),
            Err(e) => {
                use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS};
                if e.code() != ERROR_ALREADY_EXISTS.to_hresult() && e.code() != ERROR_FILE_EXISTS.to_hresult() {
                    return Err(std::io::Error::other(e));
                }
            }
        }
    }
    unreachable!()
}

/// A recording's working file left behind by an interruption (the app or the computer stopped while it recorded, or its
/// saving failed) is a video that may still play. Interrupted ones are published under their own name, with a number when
/// that is taken, so they show in Photos & captures again (REC-06). Left as they are: one still being written (any process
/// holding it open, or written in the last 30 s), and one that does not play (never deleted). Returns the published paths.
#[cfg(windows)]
pub fn recover_interrupted_recordings(dir: &Path) -> Vec<PathBuf> {
    recover_interrupted_recordings_older_than(dir, std::time::Duration::from_secs(30))
}

#[cfg(target_os = "macos")]
pub fn recover_interrupted_recordings(dir: &Path) -> Vec<PathBuf> {
    capture::recover(dir)
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn recover_interrupted_recordings(_dir: &Path) -> Vec<PathBuf> {
    Vec::new()
}

/// The microphone of the finished video at `video`, where it could not be put into it: a sound file of the same name beside it (batch 1246).
pub fn voice_beside(video: &Path) -> Option<PathBuf> {
    Some(video.with_extension("aac")).filter(|path| path.is_file())
}

/// The file at `path`, while nobody else has it.
#[cfg(any(windows, target_os = "macos"))]
fn open_alone(path: &Path) -> Option<std::fs::File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).write(true).share_mode(0).open(path).ok()
    }
    #[cfg(not(windows))]
    std::fs::File::open(path).ok().filter(|file| file.try_lock().is_ok())
}

/// Takes away what a power cut left of a video being made again with its microphone ([`voice::join`]), as large as the video itself: only once
/// that video is whole, and never one written to in the last `quiet_for`, or held.
#[cfg(any(windows, target_os = "macos"))]
fn remove_half_joined(dir: &Path, quiet_for: std::time::Duration) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for entry in read.flatten() {
        let (half, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
        let Some(video) = name.strip_suffix(".two").filter(|v| v.ends_with(".mp4") && [RECORDING_PREFIX, EDIT_PREFIX].iter().any(|p| v.starts_with(p))) else { continue };
        let video = dir.join(video);
        let quiet = entry.metadata().and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age >= quiet_for));
        // (Each let go at once: Windows would keep the next one from reading it.)
        let alone = |path: &Path| open_alone(path).map(drop).is_some();
        if quiet && alone(&video) && voice::whole_file(&video) && probe_mp4(&video).is_ok_and(|info| info.video_frames > 0) && alone(&half) {
            let _ = std::fs::remove_file(half);
        }
    }
}

/// Working files found not to play, by path, length and time written: not read again until they change.
#[cfg(windows)]
static NOT_PLAYABLE: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<(PathBuf, u64, std::time::SystemTime)>>> =
    std::sync::LazyLock::new(Default::default);

#[cfg(windows)]
fn recover_interrupted_recordings_older_than(dir: &Path, quiet_for: std::time::Duration) -> Vec<PathBuf> {
    remove_half_joined(dir, quiet_for);
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out = Vec::new();
    for entry in read.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(rest) = name.strip_prefix(RECORDING_PREFIX) else { continue };
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4")) || !path.is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let Ok(modified) = meta.modified() else { continue };
        if !modified.elapsed().is_ok_and(|age| age >= quiet_for) {
            continue;
        }
        // Being made again with its microphone, or just stopped so: once it has another name, what is left of that would never be found.
        if std::fs::metadata(voice::half(&path)).and_then(|m| m.modified()).is_ok_and(|at| !at.elapsed().is_ok_and(|age| age >= quiet_for)) {
            continue;
        }
        // A file found not to play is looked at again only once it changes: every scan of the folder (the gallery's, the
        // overlay's) would otherwise read it again.
        let version = (path.clone(), meta.len(), modified);
        if NOT_PLAYABLE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&version) {
            continue;
        }
        // Held open by anyone (the recorder writing it): not ours to move.
        let Some(mut file) = open_alone(&path) else { continue };
        if let Ok(Some(end)) = fmp4::intact_prefix(&mut file) {
            // A torn mdat makes some readers fail only at the end. Verify the
            // complete fragments separately before replacing the working file.
            use std::io::{Read, Seek};
            let Ok(copy) = reserve_working(dir, "recover", EDIT_PREFIX) else { continue };
            let repair = (|| -> std::io::Result<()> {
                file.rewind()?;
                let mut dst = std::fs::File::options().write(true).open(&copy)?;
                if std::io::copy(&mut (&mut file).take(end), &mut dst)? != end {
                    return Err(std::io::ErrorKind::UnexpectedEof.into());
                }
                dst.sync_all()?;
                drop(dst);
                fmp4::time_every_fragment(&copy)?;
                if !probe_mp4(&copy).is_ok_and(|info| info.video_frames > 0) {
                    return Err(std::io::ErrorKind::InvalidData.into());
                }
                drop(file);
                std::fs::rename(&copy, &path)
            })();
            if let Err(e) = repair {
                let _ = std::fs::remove_file(copy);
                orbiters_core::log_warn!("video fragment recovery failed: {}", e.kind());
                continue;
            }
        } else {
            drop(file);
            if meta.len() == 0 || !probe_mp4(&path).is_ok_and(|info| info.video_frames > 0) {
                NOT_PLAYABLE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(version);
                continue;
            }
        }
        let base = rest.strip_suffix(".mp4").or_else(|| rest.strip_suffix(".MP4")).unwrap_or(rest);
        edit::index_with_voice(&path);
        if let Ok(published) = publish_video(&path, base) {
            mic_file::keep(&path, &published);
            out.push(published);
        }
    }
    out
}

/// A recording may run only while its originating overlay shows the recording control.
/// The deadline is on the same monotonic clock in the service and its overlay process.
#[derive(Default)]
pub struct RecordingControl {
    stop: AtomicBool,
    shown_ns: AtomicU64,
    /// The person turned the microphone off since it started.
    mic_off: AtomicBool,
    /// Why nothing is heard of the microphone, while that is so.
    mic_missing: std::sync::Mutex<Option<String>>,
}

impl RecordingControl {
    pub fn stop(&self) { self.stop.store(true, Ordering::Release); }
    pub fn shown(&self, at_ns: u64) { self.shown_ns.fetch_max(at_ns, Ordering::Release); }
    pub fn stopped(&self) -> bool { self.stop.load(Ordering::Acquire) }
    pub fn visible(&self, now: u64) -> bool {
        let shown = self.shown_ns.load(Ordering::Acquire);
        !self.stopped() && shown != 0 && now.saturating_sub(shown) < 1_500_000_000
    }
    /// Records the microphone from now on, or not: its track goes on in silence.
    pub fn mic(&self, on: bool) {
        self.mic_off.store(!on, Ordering::Release);
        if !on {
            self.set_mic_missing(None);
        }
    }
    pub fn mic_on(&self) -> bool { !self.mic_off.load(Ordering::Acquire) }
    pub fn mic_missing(&self) -> Option<String> {
        self.mic_missing.locked().clone()
    }
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
    pub(crate) fn set_mic_missing(&self, why: Option<String>) {
        *self.mic_missing.locked() = why;
    }
}

/// Runs on the controller's joinable worker. Progress follows submitted video frames.
pub fn record(config: RecordConfig, control: Arc<RecordingControl>, progress: impl FnMut(RecordProgress<'_>), warn_system_audio: impl FnOnce() + Send + 'static) -> anyhow::Result<RecordResult> {
    #[cfg(any(windows, target_os = "macos"))]
    return capture::run_recording(config, control, progress, warn_system_audio);
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (config, control, progress, warn_system_audio);
        anyhow::bail!("{}", tr("Quick video recording is only available on Windows for now."))
    }
}

/// Probes an `.mp4` file (dimensions, duration, frame count, audio presence).
pub fn probe_mp4(path: &Path) -> anyhow::Result<Mp4Info> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        probe::probe_mp4(path)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = path;
        anyhow::bail!("{}", tr("Video probing is only available on Windows for now."))
    }
}

/// Extracts a preview frame of an `.mp4` file as RGBA pixels scaled to at most `max_width` wide.
pub fn extract_thumbnail(path: &Path, max_width: u32) -> anyhow::Result<(u32, u32, Vec<u8>)> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        probe::extract_thumbnail(path, max_width)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (path, max_width);
        anyhow::bail!("{}", tr("Video thumbnails are only available on Windows for now."))
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    /// Serializes heavy Media Foundation hardware-encoder round-trip tests so `--test-threads=6`
    /// never exhausts consumer GPU NVENC concurrent session limits inside a single test process.
    #[cfg(windows)]
    static MF_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn only_a_recent_visible_indicator_permits_capture_and_stop_is_final() {
        let control = RecordingControl::default();
        assert!(!control.visible(100));
        control.shown(100);
        assert!(control.visible(101));
        assert!(!control.visible(1_500_000_100));
        control.stop();
        control.shown(2_000_000_000);
        assert!(!control.visible(2_000_000_000));
    }

    #[test]
    fn disk_space_check_rejects_impossible_requirement_with_clear_message() {
        let dir = std::env::temp_dir();
        assert!(check_disk_space_at(&dir, 1024).is_ok());
        let err = check_disk_space_at(&dir, u64::MAX / 2).unwrap_err().to_string();
        assert!(err.contains("disk space") || err.contains("MB"), "{err}");
    }

    #[test]
    fn next_video_path_avoids_collisions_and_sanitizes_world_name() {
        let dir = std::env::temp_dir().join(format!("orbiters-video-path-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let base = video_base("My: World? / Test");
        let p1 = reserve_video(&dir, &base).unwrap();
        assert!(p1.extension().is_some_and(|e| e == "mp4"));
        std::fs::write(&p1, b"x").unwrap();
        let p2 = reserve_video(&dir, &base).unwrap();
        assert_eq!(std::fs::read(&p1).unwrap(), b"x");
        assert!(p2.is_file());
        assert_ne!(p1, p2);
        assert!(!is_finished_video(&p1));
        #[cfg(windows)]
        {
            let existing = dir.join(format!("{base}.mp4"));
            std::fs::write(&existing, b"keep").unwrap();
            let final_path = publish_video(&p1, &base).unwrap();
            assert!(is_finished_video(&final_path));
            assert_eq!(std::fs::read(&existing).unwrap(), b"keep");
            assert_eq!(std::fs::read(&final_path).unwrap(), b"x");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    fn make_synthetic_bgra(w: u32, h: u32, frame: u32) -> Vec<u8> {
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let bar_x = ((frame * 16) % w.max(1)) as usize;
        for y in 0..h as usize {
            let g = (y * 255 / h.max(1) as usize) as u8;
            for x in 0..w as usize {
                let i = (y * w as usize + x) * 4;
                let in_bar = x >= bar_x && x < (bar_x + 48).min(w as usize);
                let (r, gg, b) = if in_bar {
                    (240, 80, 90)
                } else {
                    ((x * 255 / w.max(1) as usize) as u8, g, 160u8)
                };
                buf[i] = b;
                buf[i + 1] = gg;
                buf[i + 2] = r;
                buf[i + 3] = 255;
            }
        }
        buf
    }

    #[cfg(windows)]
    fn make_sine_pcm_chunk(chunk_idx: u64) -> Vec<u8> {
        use crate::mixer::{CHUNK_FRAMES, SAMPLE_RATE};
        let mut bytes = Vec::with_capacity(CHUNK_FRAMES * 4);
        let freq = 440.0f64;
        for i in 0..CHUNK_FRAMES {
            let n = chunk_idx * CHUNK_FRAMES as u64 + i as u64;
            let s = (2.0 * std::f64::consts::PI * freq * n as f64 / SAMPLE_RATE as f64).sin() * 0.25;
            let q = (s * 32767.0).round() as i16;
            bytes.extend_from_slice(&q.to_le_bytes());
            bytes.extend_from_slice(&q.to_le_bytes());
        }
        bytes
    }

    #[cfg(windows)]
    #[test]
    fn recording_cards_keep_rows_aligned_and_skip_a_black_lead_in() {
        let _guard = MF_TEST_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        use crate::encoder::{EncoderConfig, MfEncoder};
        use orbiters_core::video::CropRect;
        let (w,h) = (2280,1282);
        let crop = CropRect { x: 0, y: 0, width: w, height: h };
        let dir = std::env::temp_dir().join(format!("orbiters-video-poster-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut results = Vec::new();
        for black in [false, true] {
            let path = dir.join(format!("test-{black}.mp4"));
            let mut enc = MfEncoder::open(EncoderConfig {
                path: path.clone(), out_width: w, out_height: h, fps: 30,
                bitrate_bps: 12_000_000, with_audio: false, fragmented: true,
            }, None).unwrap();
            let bgra = make_synthetic_bgra(w, h, 0);
            for f in 0..18 {
                let pts = f * 10_000_000 / 30;
                if black && f < 6 {
                    enc.write_black_frame(pts, 333_333).unwrap();
                } else {
                    enc.write_rgba_frame(&bgra, w, h, w as usize * 4, true, crop, pts, 333_333).unwrap();
                }
            }
            enc.finalize().unwrap();
            let (tw, th, pixels) = extract_thumbnail(&path, 560).unwrap();
            let mut bad = 0;
            for y in 0..th {
                for x in [80, 480] {
                    let i = ((y*tw+x)*4) as usize;
                    if (pixels[i] as i32 - (255*x/tw) as i32).abs() > 35 || (pixels[i+1] as i32 - (255*y/th) as i32).abs() > 35 { bad += 1; }
                }
            }
            results.push(bad);
            std::fs::remove_file(path).unwrap();
        }
        let _ = std::fs::remove_dir(dir);
        assert!(results.iter().all(|n| *n < 10), "incorrect colour samples in gradient and black-then-gradient: {results:?}");
    }

    /// Round-trip test: synthetic GPU frames + 440 Hz stereo audio -> playable `.mp4` with verified duration,
    /// frame count, dimensions, audio track, and thumbnail extraction.
    #[cfg(windows)]
    #[test]
    fn synthetic_round_trip_produces_playable_mp4_with_video_and_audio() {
        let _guard = MF_TEST_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        use crate::encoder::{create_synthetic_bgra_texture, create_video_device, has_mp4_signature, EncoderConfig, MfEncoder};
        use crate::mixer::CHUNK_DURATION_100NS;
        use orbiters_core::video::CropRect;

        let dir = std::env::temp_dir().join(format!("orbiters-video-rt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("roundtrip.mp4");

        let (w, h, fps, frames) = (640u32, 360u32, 30u32, 45u64); // 1.5 s
        let (dev, ctx) = create_video_device().expect("D3D11 device");
        let mut enc = MfEncoder::open(
            EncoderConfig {
                path: path.clone(),
                out_width: w,
                out_height: h,
                fps,
                bitrate_bps: 3_000_000,
                with_audio: true,
                fragmented: true,
            },
            Some((dev.clone(), ctx.clone())),
        )
        .expect("open encoder");

        let frame_dur = 10_000_000 / fps as i64;
        let crop = CropRect { x: 0, y: 0, width: w, height: h };
        let mut audio_idx = 0u64;
        for f in 0..frames {
            let pts = f as i64 * frame_dur;
            let bgra = make_synthetic_bgra(w, h, f as u32);
            let tex = create_synthetic_bgra_texture(&dev, w, h, &bgra).unwrap();
            if enc.write_gpu_frame(&tex, crop, pts, frame_dur).is_err() {
                enc.write_rgba_frame(&bgra, w, h, (w * 4) as usize, true, crop, pts, frame_dur).unwrap();
            }
            while (audio_idx as i64) * CHUNK_DURATION_100NS <= pts {
                let pcm = make_sine_pcm_chunk(audio_idx);
                enc.write_audio_pcm(&pcm, audio_idx as i64 * CHUNK_DURATION_100NS, CHUNK_DURATION_100NS).unwrap();
                audio_idx += 1;
            }
        }
        let stats = enc.finish_recording().expect("finalize");
        assert_eq!(stats.video_frames, frames);
        assert!(has_mp4_signature(&path), "valid ftyp header");
        let bytes = std::fs::read(&path).unwrap();
        assert!(!bytes.windows(4).any(|s| s == b"moof"), "finished recordings need one ordinary index");
        for table in [b"stco", b"stsz", b"stts"] {
            assert!(bytes.windows(4).any(|s| s == table));
        }

        let info = probe_mp4(&path).expect("probe_mp4");
        assert_eq!((info.width, info.height), (w, h));
        assert!(info.video_frames >= frames - 2, "frames: {} vs {frames}", info.video_frames);
        assert!((info.duration_s - 1.5).abs() < 0.35, "duration: {:.3}s", info.duration_s);
        assert!(info.has_audio && info.audio_packets > 0, "audio track missing: {info:?}");

        let (tw, th, rgba) = extract_thumbnail(&path, 320).expect("thumbnail");
        assert_eq!(tw, 320);
        assert_eq!(th, 180);
        assert_eq!(rgba.len(), (tw * th * 4) as usize);
        assert!(rgba.iter().any(|&v| v > 20), "thumbnail should not be blank");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Vertical 9:16 crop-to-guide round trip: 1280x720 source cropped to 9:16 gives a vertical playable MP4
    /// with even dimensions (406x720).
    #[cfg(windows)]
    #[test]
    fn crop_to_guide_produces_vertical_9x16_video() {
        let _guard = MF_TEST_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        use crate::encoder::{EncoderConfig, MfEncoder};
        use orbiters_core::video::{output_dimensions, FramingGuide, VideoResolution};

        let dir = std::env::temp_dir().join(format!("orbiters-video-crop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("vertical-9x16.mp4");

        let (src_w, src_h) = (1280u32, 720u32);
        let (crop, out_w, out_h) = output_dimensions(src_w, src_h, VideoResolution::P1080, FramingGuide::Ratio9x16, true);
        assert!(out_h > out_w && out_w % 2 == 0 && out_h % 2 == 0, "vertical even dims: {out_w}x{out_h}");

        let mut enc = MfEncoder::open(
            EncoderConfig {
                path: path.clone(),
                out_width: out_w,
                out_height: out_h,
                fps: 30,
                bitrate_bps: 3_000_000,
                with_audio: false,
                fragmented: true,
            },
            None,
        )
        .expect("open encoder");

        let frame_dur = 10_000_000 / 30;
        for f in 0..20u64 {
            let bgra = make_synthetic_bgra(src_w, src_h, f as u32);
            enc.write_rgba_frame(&bgra, src_w, src_h, (src_w * 4) as usize, true, crop, f as i64 * frame_dur, frame_dur).unwrap();
        }
        enc.finalize().unwrap();
        let info = probe_mp4(&path).unwrap();
        assert_eq!((info.width, info.height), (out_w, out_h));
        assert!(info.video_frames >= 18);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Interrupted recording test: a fragmented MP4 stopped abruptly WITHOUT calling `Finalize()` (simulating
    /// app crash / power loss) must still leave a playable file with decoded frames.
    #[cfg(windows)]
    #[test]
    fn interrupted_fragmented_recording_remains_playable() {
        let _guard = MF_TEST_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        use crate::encoder::{has_mp4_signature, EncoderConfig, MfEncoder};
        use crate::mixer::CHUNK_DURATION_100NS;
        use orbiters_core::video::CropRect;

        let dir = std::env::temp_dir().join(format!("orbiters-video-interrupt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("interrupted.mp4");

        let (w, h, fps) = (640u32, 360u32, 30u32);
        let mut enc = MfEncoder::open(
            EncoderConfig {
                path: path.clone(),
                out_width: w,
                out_height: h,
                fps,
                bitrate_bps: 2_500_000,
                with_audio: true,
                fragmented: true,
            },
            None,
        )
        .expect("open fMP4 encoder");
        assert!(enc.fragmented(), "expected fragmented MP4 sink on Windows");

        // Write 3.5 seconds so at least one fMP4 fragment flushes to disk before abrupt abort.
        let frame_dur = 10_000_000 / fps as i64;
        let crop = CropRect { x: 0, y: 0, width: w, height: h };
        let mut audio_idx = 0u64;
        for f in 0..105u64 {
            let pts = f as i64 * frame_dur;
            let bgra = make_synthetic_bgra(w, h, f as u32);
            enc.write_rgba_frame(&bgra, w, h, (w * 4) as usize, true, crop, pts, frame_dur).unwrap();
            while (audio_idx as i64) * CHUNK_DURATION_100NS <= pts {
                let pcm = make_sine_pcm_chunk(audio_idx);
                enc.write_audio_pcm(&pcm, audio_idx as i64 * CHUNK_DURATION_100NS, CHUNK_DURATION_100NS).unwrap();
                audio_idx += 1;
            }
        }
        // Simulate abrupt interruption: drop without Finalize().
        enc.abort_without_finalize();
        assert!(has_mp4_signature(&path), "interrupted fMP4 must still have ftyp header");

        let info = probe_mp4(&path).expect("interrupted fMP4 must still open and decode");
        assert_eq!((info.width, info.height), (w, h));
        assert!(info.video_frames >= 30, "expected playable frames from flushed fragments, got {}", info.video_frames);
        assert!(info.duration_s >= 1.0, "expected >= 1.0 s playable duration, got {:.2}s", info.duration_s);

        // Cut the last media payload itself, not just the index. The gallery
        // must publish a file which decodes right through its last full fragment.
        let working = dir.join(format!("{RECORDING_PREFIX}cut.mp4"));
        std::fs::rename(&path, &working).unwrap();
        let mut file = std::fs::File::options().read(true).write(true).open(&working).unwrap();
        let len = file.metadata().unwrap().len();
        file.set_len(len - 1).unwrap();
        let keep = fmp4::intact_prefix(&mut file).unwrap().expect("last fragment was cut");
        assert!(keep < len - 1);
        drop(file);
        let recovered = recover_interrupted_recordings_older_than(&dir, std::time::Duration::ZERO);
        assert_eq!(recovered, vec![dir.join("cut.mp4")]);
        let saved = probe_mp4(&recovered[0]).expect("play through the cut");
        assert!(saved.video_frames > 0 && saved.video_frames <= info.video_frames);
        assert!(saved.duration_s >= info.duration_s - 0.6, "lost more than the cut fragment");
        assert_eq!(fmp4::intact_prefix(&mut std::fs::File::open(&recovered[0]).unwrap()).unwrap(), None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// REC-06: a recording interrupted after its fragments were written stayed under its working name, which Photos & captures
    /// never lists. It is published under its own name now; one still held open (being recorded), one that does not play, and
    /// an edited copy's working file are left as they are.
    #[cfg(windows)]
    #[test]
    fn an_interrupted_recording_is_found_again_and_published() {
        let _guard = MF_TEST_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        use crate::encoder::{EncoderConfig, MfEncoder};
        use orbiters_core::video::CropRect;
        let dir = std::env::temp_dir().join(format!("orbiters-video-recover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let working = reserve_video(&dir, "VRChat 2026-12-14 10-00-00").unwrap();
        let (w, h, fps) = (320u32, 180u32, 30u32);
        let mut enc = MfEncoder::open(
            EncoderConfig { path: working.clone(), out_width: w, out_height: h, fps, bitrate_bps: 1_000_000, with_audio: false, fragmented: true },
            None,
        )
        .unwrap();
        let frame_dur = 10_000_000 / fps as i64;
        for f in 0..90u64 {
            let bgra = make_synthetic_bgra(w, h, f as u32);
            enc.write_rgba_frame(&bgra, w, h, (w * 4) as usize, true, CropRect { x: 0, y: 0, width: w, height: h }, f as i64 * frame_dur, frame_dur).unwrap();
        }
        enc.abort_without_finalize();
        assert!(!is_finished_video(&working), "the working file is not listed");
        let junk = reserve_video(&dir, "VRChat 2026-12-14 11-00-00").unwrap();
        std::fs::write(&junk, b"not a video").unwrap();
        let held = reserve_video(&dir, "VRChat 2026-12-14 12-00-00").unwrap();
        std::fs::copy(&working, &held).unwrap();
        let export = reserve_export(&dir, "Clip edited").unwrap();
        std::fs::copy(&working, &export).unwrap();
        assert!(!is_finished_video(&export));

        let open = std::fs::OpenOptions::new().read(true).write(true).open(&held).unwrap();
        assert!(recover_interrupted_recordings(&dir).is_empty(), "nothing written in the last 30 s is moved");
        let recovered = recover_interrupted_recordings_older_than(&dir, std::time::Duration::ZERO);
        drop(open);
        let published = dir.join("VRChat 2026-12-14 10-00-00.mp4");
        assert_eq!(recovered, vec![published.clone()]);
        assert!(is_finished_video(&published) && !working.exists());
        assert!(probe_mp4(&published).unwrap().video_frames >= 30, "it plays");
        assert!(junk.exists(), "one that does not play is kept as it is");
        assert!(held.exists(), "one held open by its recorder is not moved");
        assert!(export.exists(), "an edited copy's working file is not a recording");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Also verify Drop finalizes cleanly when a recording is dropped normally (e.g., app quitting).
    #[cfg(windows)]
    #[test]
    fn dropping_encoder_finalizes_cleanly() {
        let _guard = MF_TEST_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        use crate::encoder::{EncoderConfig, MfEncoder};
        use orbiters_core::video::CropRect;

        let dir = std::env::temp_dir().join(format!("orbiters-video-drop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("dropped.mp4");

        let (w, h, fps) = (640u32, 360u32, 30u32);
        {
            let mut enc = MfEncoder::open(
                EncoderConfig {
                    path: path.clone(),
                    out_width: w,
                    out_height: h,
                    fps,
                    bitrate_bps: 2_500_000,
                    with_audio: false,
                    fragmented: true,
                },
                None,
            )
            .unwrap();
            let frame_dur = 10_000_000 / fps as i64;
            let crop = CropRect { x: 0, y: 0, width: w, height: h };
            for f in 0..20u64 {
                let bgra = make_synthetic_bgra(w, h, f as u32);
                enc.write_rgba_frame(&bgra, w, h, (w * 4) as usize, true, crop, f as i64 * frame_dur, frame_dur).unwrap();
            }
            // Drop without explicit finalize()!
        }
        let info = probe_mp4(&path).expect("dropped encoder must produce playable mp4");
        assert!(info.video_frames >= 18);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn player_decodes_plays_seeks_steps_and_releases_file_on_drop() {
        let _guard = MF_TEST_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        use crate::encoder::{EncoderConfig, MfEncoder};
        use crate::mixer::CHUNK_DURATION_100NS;
        use crate::player::{AudioSink, VideoPlayer};
        use orbiters_core::video::CropRect;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;

        struct CountingSink(AtomicUsize);
        impl AudioSink for CountingSink {
            fn push(&self, samples: &[f32]) {
                self.0.fetch_add(samples.len() / 2, Ordering::Relaxed);
            }
            fn clear(&self) {}
            fn buffered_frames(&self) -> usize { 0 }
            fn set_volume(&self, _: f32) {}
            fn set_muted(&self, _: bool) {}
            fn set_paused(&self, _: bool) {}
        }

        let dir = std::env::temp_dir().join(format!("orbiters-video-player-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sample.mp4");

        let (w, h, fps, frames) = (320u32, 180u32, 30u32, 60u64); // 2.0 s
        let mut enc = MfEncoder::open(
            EncoderConfig {
                path: path.clone(),
                out_width: w,
                out_height: h,
                fps,
                bitrate_bps: 1_500_000,
                with_audio: true,
                fragmented: true,
            },
            None,
        )
        .unwrap();
        let frame_dur = 10_000_000 / fps as i64;
        let crop = CropRect { x: 0, y: 0, width: w, height: h };
        let mut audio_idx = 0u64;
        for f in 0..frames {
            let pts = f as i64 * frame_dur;
            let bgra = make_synthetic_bgra(w, h, f as u32);
            enc.write_rgba_frame(&bgra, w, h, (w * 4) as usize, true, crop, pts, frame_dur).unwrap();
            while (audio_idx as i64) * CHUNK_DURATION_100NS <= pts {
                let pcm = make_sine_pcm_chunk(audio_idx);
                enc.write_audio_pcm(&pcm, audio_idx as i64 * CHUNK_DURATION_100NS, CHUNK_DURATION_100NS).unwrap();
                audio_idx += 1;
            }
        }
        enc.finalize().unwrap();

        let sink = Arc::new(CountingSink(AtomicUsize::new(0)));
        let repaints = Arc::new(AtomicUsize::new(0));
        let rp = repaints.clone();
        {
            let player = VideoPlayer::open(
                path.clone(),
                false,
                Some(sink.clone()),
                Arc::new(move || { rp.fetch_add(1, Ordering::Relaxed); }),
            )
            .expect("open VideoPlayer");

            let st = player.wait_ready(Duration::from_secs(5));
            assert!(st.error.is_none(), "unexpected player error: {:?}", st.error);
            assert_eq!((st.width, st.height), (w, h));
            assert!(st.has_audio);
            assert!(st.duration_s >= 1.5, "duration {:.2}s", st.duration_s);

            let first = player.current_frame().expect("first frame decoded on open");
            assert_eq!((first.width, first.height), (w, h));
            assert_eq!(first.rgba.len(), (w * h * 4) as usize);

            // Step forward one frame.
            player.step_frame(1);
            std::thread::sleep(Duration::from_millis(120));
            let after_step = player.current_frame().unwrap();
            assert!(after_step.serial > first.serial, "step_frame advances serial");

            // Seek to 1.0 s.
            player.seek(1.0);
            std::thread::sleep(Duration::from_millis(180));
            let after_seek = player.state();
            assert!(after_seek.position_s >= 0.75, "seek moved position to {:.2}s", after_seek.position_s);

            // Play briefly and verify audio flows to sink.
            player.play();
            std::thread::sleep(Duration::from_millis(260));
            player.pause();
            assert!(sink.0.load(Ordering::Relaxed) > 0, "audio frames must be delivered to AudioSink");
            assert!(repaints.load(Ordering::Relaxed) > 0);
        }

        // Dropping VideoPlayer must release the OS file handle so rename/delete succeeds immediately.
        std::fs::remove_file(&path).expect("file handle released cleanly on VideoPlayer drop");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn export_trim_and_crop_produce_playable_new_files_without_touching_original() {
        let _guard = MF_TEST_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        use crate::edit::{export_edited_video, VideoEditOptions};
        use crate::encoder::{EncoderConfig, MfEncoder};
        use crate::mixer::CHUNK_DURATION_100NS;
        use orbiters_core::video::{CropRect, FramingGuide, VideoQuality};

        let dir = std::env::temp_dir().join(format!("orbiters-video-edit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("source.mp4");

        let (w, h, fps, frames) = (640u32, 360u32, 30u32, 60u64); // 2.0 s
        let mut enc = MfEncoder::open(
            EncoderConfig {
                path: src.clone(),
                out_width: w,
                out_height: h,
                fps,
                bitrate_bps: 2_000_000,
                with_audio: true,
                fragmented: true,
            },
            None,
        )
        .unwrap();
        let frame_dur = 10_000_000 / fps as i64;
        let crop = CropRect { x: 0, y: 0, width: w, height: h };
        let mut audio_idx = 0u64;
        for f in 0..frames {
            let pts = f as i64 * frame_dur;
            let bgra = make_synthetic_bgra(w, h, f as u32);
            enc.write_rgba_frame(&bgra, w, h, (w * 4) as usize, true, crop, pts, frame_dur).unwrap();
            while (audio_idx as i64) * CHUNK_DURATION_100NS <= pts {
                let pcm = make_sine_pcm_chunk(audio_idx);
                enc.write_audio_pcm(&pcm, audio_idx as i64 * CHUNK_DURATION_100NS, CHUNK_DURATION_100NS).unwrap();
                audio_idx += 1;
            }
        }
        enc.finalize().unwrap();
        let orig_bytes = std::fs::metadata(&src).unwrap().len();

        // 1) Trim-only export (attempts lossless stream copy, falls back cleanly if needed).
        let trimmed = export_edited_video(
            &src,
            VideoEditOptions {
                start_s: 0.4,
                end_s: Some(1.4),
                guide: FramingGuide::None,
                crop_norm: None,
                prefer_stream_copy: true,
                quality: VideoQuality::Balanced,
                cancel: None,
            },
            |_| {},
        )
        .expect("trim export");
        assert_ne!(trimmed.path, src);
        assert!(trimmed.path.is_file());
        let trim_info = probe_mp4(&trimmed.path).expect("probe trimmed");
        assert_eq!((trim_info.width, trim_info.height), (w, h));
        assert!(trim_info.video_frames >= 10, "trimmed frames: {}", trim_info.video_frames);

        // 2) Trim + 9:16 crop export (re-encodes via MfEncoder into vertical even dimensions with audio).
        let cropped = export_edited_video(
            &src,
            VideoEditOptions {
                start_s: 0.2,
                end_s: Some(1.2),
                guide: FramingGuide::Ratio9x16,
                crop_norm: None,
                prefer_stream_copy: true,
                quality: VideoQuality::Balanced,
                cancel: None,
            },
            |_| {},
        )
        .expect("crop export");
        assert!(!cropped.stream_copied);
        assert!(cropped.height > cropped.width && cropped.width % 2 == 0 && cropped.height % 2 == 0);
        let crop_info = probe_mp4(&cropped.path).expect("probe cropped");
        assert_eq!((crop_info.width, crop_info.height), (cropped.width, cropped.height));
        assert!(crop_info.video_frames >= 18, "cropped frames: {}", crop_info.video_frames);
        assert!(crop_info.has_audio, "cropped export must preserve audio track");

        // Original is untouched.
        assert_eq!(std::fs::metadata(&src).unwrap().len(), orig_bytes);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
