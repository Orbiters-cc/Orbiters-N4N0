//! Quick video recording controller (`orbiters-video`) and cached metadata/thumbnails for Photos & captures.

use super::{Controller, Notice, NoticeKind, Shared, STREAM_OWNER_VIDEO};
use crate::state::{Snapshot, VideoRecState, VideoRecStatus};
use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
mod mac;

#[derive(Clone)]
pub(super) struct VideoGame {
    pid: u32,
    owner: u32,
    window: Option<isize>,
    #[cfg(target_os = "macos")]
    route: Option<u64>,
    #[cfg(target_os = "macos")]
    options: orbiters_video::capture::RecordingOptions,
}

#[cfg(not(target_os = "macos"))]
impl VideoGame {
    fn find(_: &Controller, snap: &Snapshot, _: bool) -> Result<Self, &'static str> {
        let pid = snap.vrchat.pid.ok_or(orbiters_i18n::mark("Start VRChat first to record a video."))?;
        if snap.vrchat.runs.len() > 1 {
            return Err(orbiters_i18n::mark("Video recording needs a single running VRChat game."));
        }
        Ok(Self { pid, owner: pid, window: None })
    }

    pub(super) fn current(&self, _: &Controller, snap: &Snapshot) -> bool {
        snap.vrchat.pid == Some(self.pid) && snap.vrchat.runs.len() <= 1
    }

    fn record(self, ctl: Shared, config: orbiters_video::RecordConfig, control: Arc<orbiters_video::RecordingControl>, progress: impl FnMut(orbiters_video::RecordProgress<'_>)) -> anyhow::Result<orbiters_video::RecordResult> {
        orbiters_video::record(config, control, progress, move || {
            ctl.notify(NoticeKind::Warning, tr("Per-app sound isn't available on this Windows version: this video has no game sound."));
        })
    }
}

pub(super) fn camera_pid(snap: &Snapshot) -> Option<u32> {
    if orbiters_core::here::HERE.video_recording { snap.vrchat.pid } else { snap.launcher.desktop_game.filter(|_| snap.launcher.camera) }
}

#[cfg(not(target_os = "macos"))]
pub(super) fn local_camera(_: &Controller, _: &Snapshot) -> bool { true }

#[cfg(target_os = "macos")]
pub(super) use mac::local_camera;

/// Each index file's revision (one in the app; tests write their own), so a write to one never looks like a change of another.
static INDEX_REVS: std::sync::Mutex<Vec<(PathBuf, u64)>> = std::sync::Mutex::new(Vec::new());
static INDEX_MUTEX: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Monotonic revision bumped whenever video metadata (favourite, notes, rename, delete, new/edited video) changes.
pub fn index_revision() -> u64 {
    index_revision_at(&index_file())
}

fn index_revision_at(path: &Path) -> u64 {
    let revs = INDEX_REVS.locked();
    revs.iter().find(|(p, _)| p == path).map_or(1, |(_, r)| *r)
}

fn bump_index_revision(path: &Path) {
    let mut revs = INDEX_REVS.locked();
    match revs.iter_mut().find(|(p, _)| p == path) {
        Some((_, r)) => *r += 1,
        None => revs.push((path.to_path_buf(), 2)),
    }
}

/// Cached metadata for a recorded `.mp4` video (kept in `cache_dir()/videos/index.json` so the user's Videos folder
/// holds only clean `.mp4` files).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct VideoMeta {
    pub path: PathBuf,
    /// Stable collision-safe content fingerprint (length + sampled head/mid/tail SHA-256) so notes, favourites,
    /// world, people, and thumbnails survive folder moves and renames without colliding with unrelated same-named files.
    #[serde(default)]
    pub content_id: Option<String>,
    pub world_id: String,
    pub world_name: String,
    pub instance: Option<String>,
    pub taken: u64,
    pub duration_s: f64,
    pub width: u32,
    pub height: u32,
    pub thumbnail: Option<PathBuf>,
    #[serde(default)]
    pub people: Vec<String>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub favorite: bool,
}

/// Active recording handle held by [`Controller`].
#[derive(Default)]
pub(super) struct ActiveVideo {
    control: Option<Arc<orbiters_video::RecordingControl>>,
    #[cfg(target_os = "macos")]
    interrupted: bool,
    worker: Option<std::thread::JoinHandle<()>>,
    shutdown: bool,
    game: Option<VideoGame>,
    /// Last pre-start notice emitted (deduplicates repeated rapid presses within 3 s).
    last_refusal: Option<(String, Instant)>,
    /// Since when the line about the microphone is on the screen ([`VideoRecStatus::mic_waits`]).
    line_since: Option<Instant>,
}

/// How long that line is on the screen before the microphone is listened to: read, and time to press its Turn off.
const LINE_FOR: Duration = Duration::from_secs(5);

/// A video of someone not told yet that their microphone is recorded: it starts at once and says so, and nothing is listened to until that was on the
/// screen ([`Controller::line_on_screen`]). Two things can say it, so one of them shows this video, whatever it was started from.
fn tell_first(status: &mut VideoRecStatus, control: &orbiters_video::RecordingControl) {
    if !status.mic_track {
        return;
    }
    (status.mic_line, status.mic_waits) = (true, true);
    if status.from_vr {
        status.capsule = true;
    } else {
        status.desktop_badge = true;
    }
    control.mic(false);
}

/// Clear the indicator and overlay capture affinity even if finalization or error reporting unwinds.
struct VideoSessionGuard(Shared);

impl Drop for VideoSessionGuard {
    fn drop(&mut self) {
        let mut active = self.0.video_rec.locked();
        active.control = None;
        #[cfg(target_os = "macos")]
        { active.interrupted = false; }
        active.game = None;
        active.line_since = None;
        self.0.update(|s| s.video_rec = VideoRecStatus::default());
    }
}

/// RAII guard that always releases `STREAM_OWNER_VIDEO` on every exit path (normal stop, VRChat closing,
/// error, app shutdown, or panic) so VRChat's exact prior camera mode and stream setting are restored.
struct CameraStreamGuard {
    ctl: Shared,
    active: bool,
}

impl Drop for CameraStreamGuard {
    fn drop(&mut self) {
        if self.active {
            self.ctl.release_camera_stream(STREAM_OWNER_VIDEO);
        }
    }
}

fn cache_root() -> PathBuf {
    orbiters_core::paths::cache_dir().join("videos")
}

fn index_file() -> PathBuf {
    cache_root().join("index.json")
}

/// Computes a fast, collision-safe content fingerprint for `path` (file length + head, middle, and tail 64 KiB SHA-256).
pub fn file_fingerprint(path: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    use std::io::{Read, Seek, SeekFrom};
    const CHUNK: usize = 64 * 1024;
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut h = Sha256::new();
    h.update(len.to_le_bytes());
    let mut buf = vec![0u8; CHUNK];
    let n = f.read(&mut buf).ok()?;
    h.update(&buf[..n]);
    if len > (CHUNK as u64) * 3 {
        let mid = (len / 2).saturating_sub((CHUNK / 2) as u64);
        if f.seek(SeekFrom::Start(mid)).is_ok() {
            if let Ok(m) = f.read(&mut buf) {
                h.update(&buf[..m]);
            }
        }
    }
    if len > CHUNK as u64 {
        let tail = len.saturating_sub(CHUNK as u64);
        if f.seek(SeekFrom::Start(tail)).is_ok() {
            if let Ok(t) = f.read(&mut buf) {
                h.update(&buf[..t]);
            }
        }
    }
    Some(format!("{:x}", h.finalize()))
}

/// Fingerprints already read, by file (its path, size and change time): a listing of the folder reads again only the videos
/// that changed, not three samples of every one at each new picture (Astra 1214 SOC-08).
static FINGERPRINTS: std::sync::Mutex<Option<HashMap<String, (u64, std::time::SystemTime, Option<String>)>>> = std::sync::Mutex::new(None);
/// Files kept in [`FINGERPRINTS`] at most (all of them forgotten past it).
const FINGERPRINTS_MOST: usize = 20_000;
/// Tests: the files whose fingerprint was read.
#[cfg(test)]
static FINGERPRINTED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// [`file_fingerprint`], read again only when the file's size or change time is not the one it was read at.
fn known_fingerprint(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let (len, modified) = (meta.len(), meta.modified().ok()?);
    let key = path.to_string_lossy().to_lowercase();
    if let Some((l, m, cid)) = FINGERPRINTS.locked().as_ref().and_then(|c| c.get(&key).cloned()) {
        if l == len && m == modified {
            return cid;
        }
    }
    #[cfg(test)]
    FINGERPRINTED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(path.to_path_buf());
    let cid = file_fingerprint(path);
    let mut cache = FINGERPRINTS.locked();
    let cache = cache.get_or_insert_with(HashMap::new);
    if cache.len() >= FINGERPRINTS_MOST {
        cache.clear();
    }
    cache.insert(key, (len, modified, cid.clone()));
    cid
}

// Windows cached damaged rows from the pre-decode stride. Mac cached a black lead-in.
// Give corrected previews a new key, leaving the recording and its metadata alone.
const POSTER_VERSION: &str = if cfg!(any(windows, target_os = "macos")) { "v2-" } else { "" };

fn thumb_path_in(thumbs_dir: &Path, video_path: &Path) -> PathBuf {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(video_path.to_string_lossy().to_lowercase().as_bytes());
    let hex = format!("{:x}", h.finalize());
    thumbs_dir.join(format!("{POSTER_VERSION}{}.png", &hex[..20]))
}

fn thumb_path_for_id(thumbs_dir: &Path, content_id: &str) -> PathBuf {
    let prefix: String = content_id.chars().take(24).collect();
    thumbs_dir.join(format!("{POSTER_VERSION}cid-{prefix}.png"))
}

fn resolve_thumb_path(thumbs_dir: &Path, video_path: &Path, content_id: Option<&str>) -> PathBuf {
    if let Some(cid) = content_id {
        let by_id = thumb_path_for_id(thumbs_dir, cid);
        if by_id.is_file() {
            return by_id;
        }
    }
    let by_path = thumb_path_in(thumbs_dir, video_path);
    if by_path.is_file() {
        return by_path;
    }
    match content_id {
        Some(cid) => thumb_path_for_id(thumbs_dir, cid),
        None => by_path,
    }
}

fn load_index_at(path: &Path) -> Vec<VideoMeta> {
    let Ok(Some(text)) = orbiters_core::read_text(path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<VideoMeta>>(&text).unwrap_or_default()
}

/// Loads the cached video index from `cache_dir()/videos/index.json`.
pub fn load_index() -> Vec<VideoMeta> {
    let _g = INDEX_MUTEX.locked();
    load_index_at(&index_file())
}

fn save_index_at(path: &Path, items: &[VideoMeta]) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let bytes = serde_json::to_vec(items)?;
    orbiters_core::write_atomic(path, &bytes)?;
    bump_index_revision(path);
    Ok(())
}

/// Serializes read/modify/write mutations of `index` across both threads (process mutex) and processes (OS file lock).
fn mutate_index_at<R>(index: &Path, f: impl FnOnce(&mut Vec<VideoMeta>) -> anyhow::Result<R>) -> anyhow::Result<R> {
    let _guard = INDEX_MUTEX.locked();
    if let Some(dir) = index.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let lock_path = index.with_extension("lock");
    let lock_file = std::fs::OpenOptions::new().create(true).read(true).write(true).open(&lock_path)?;
    lock_file.lock()?;
    let mut items = load_index_at(index);
    let res = f(&mut items)?;
    save_index_at(index, &items)?;
    Ok(res)
}

/// The entry of the file at `video_path`: the one recorded at that path (unless it recorded other content there), else
/// one with the same content whose recorded file is gone (the video was moved or renamed outside the app). Content alone
/// never picks an entry whose own file is still there: two identical copies of a clip keep a note each.
fn find_entry_pos(items: &[VideoMeta], video_path: &Path, content_id: Option<&str>) -> Option<usize> {
    let key = video_path.to_string_lossy().to_lowercase();
    let same_path = items.iter().position(|m| {
        m.path.to_string_lossy().to_lowercase() == key
            && match (m.content_id.as_deref(), content_id) {
                (Some(a), Some(b)) => a == b,
                _ => true,
            }
    });
    same_path.or_else(|| {
        let cid = content_id?;
        items.iter().position(|m| m.content_id.as_deref() == Some(cid) && !still_at_its_path(m))
    })
}

/// Whether an entry's own file is still where it was recorded: a file at its path with the same content. A moved or
/// renamed recording (and one whose name an unrelated file took over) is not, so its note can follow the content.
fn still_at_its_path(m: &VideoMeta) -> bool {
    m.path.is_file() && m.content_id.as_ref().is_none_or(|c| file_fingerprint(&m.path).as_ref() == Some(c))
}

fn ensure_thumbnail_in(thumbs_dir: &Path, video_path: &Path, content_id: Option<&str>) -> Option<PathBuf> {
    let thumb = resolve_thumb_path(thumbs_dir, video_path, content_id);
    if thumb.is_file() {
        return Some(thumb);
    }
    let (w, h, rgba) = orbiters_video::extract_thumbnail(video_path, 560).ok()?;
    if let Some(dir) = thumb.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let img = image::RgbaImage::from_raw(w, h, rgba)?;
    img.save(&thumb).ok()?;
    Some(thumb)
}

/// Ensures a thumbnail PNG exists in cache for `video_path`, extracting a visible frame if needed.
pub fn ensure_thumbnail(video_path: &Path) -> Option<PathBuf> {
    let cid = file_fingerprint(video_path);
    ensure_thumbnail_in(&cache_root().join("thumbs"), video_path, cid.as_deref())
}

/// Records a finished video in the metadata cache.
pub fn remember_video(meta: VideoMeta) {
    remember_video_at(&index_file(), meta).or_log("video index could not be saved");
}

fn remember_video_at(index: &Path, mut meta: VideoMeta) -> anyhow::Result<()> {
    if meta.content_id.is_none() {
        meta.content_id = file_fingerprint(&meta.path);
    }
    mutate_index_at(index, |items| {
        if let Some(pos) = find_entry_pos(items, &meta.path, meta.content_id.as_deref()) {
            items.remove(pos);
        }
        items.push(meta);
        trim_index(items, INDEX_SOFT_CAP);
        Ok(())
    })
}

/// Above this many entries the index sheds what nobody can miss: see [`trim_index`].
const INDEX_SOFT_CAP: usize = 2000;

/// Keeps the index near `cap` entries without ever losing what the user wrote. The index is the only store of a
/// video's note, favourite, world and people, so an entry whose file is still there is never dropped, and neither is
/// one with a note or a favourite (its file may only have been moved and comes back on the next scan). Only entries of
/// files that are gone and carry nothing the user wrote are shed, oldest first.
fn trim_index(items: &mut Vec<VideoMeta>, cap: usize) {
    if items.len() <= cap {
        return;
    }
    let mut sheddable: Vec<(u64, usize)> = items
        .iter()
        .enumerate()
        .filter(|(_, m)| m.notes.trim().is_empty() && !m.favorite && !m.path.is_file())
        .map(|(i, m)| (m.taken, i))
        .collect();
    sheddable.sort();
    let excess = items.len() - cap;
    let mut drop: Vec<usize> = sheddable.into_iter().take(excess).map(|(_, i)| i).collect();
    drop.sort_unstable_by(|a, b| b.cmp(a));
    for i in drop {
        items.remove(i);
    }
}

fn meta_for_at(index: &Path, video_path: &Path) -> Option<VideoMeta> {
    let cid = file_fingerprint(video_path);
    let items = load_index_at(index);
    let pos = find_entry_pos(&items, video_path, cid.as_deref())?;
    let mut m = items.into_iter().nth(pos)?;
    m.path = video_path.to_path_buf();
    Some(m)
}

/// Looks up cached metadata for `video_path` (matching by stable content identity first, then path).
pub fn meta_for(video_path: &Path) -> Option<VideoMeta> {
    let _g = INDEX_MUTEX.locked();
    meta_for_at(&index_file(), video_path)
}

fn update_video_meta_at(
    index: &Path,
    thumbs: &Path,
    video_path: &Path,
    edit: impl FnOnce(&mut VideoMeta),
) -> anyhow::Result<VideoMeta> {
    let cid = file_fingerprint(video_path);
    mutate_index_at(index, |items| {
        let mut meta = if let Some(pos) = find_entry_pos(items, video_path, cid.as_deref()) {
            items.remove(pos)
        } else {
            let taken = std::fs::metadata(video_path)
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let thumb = resolve_thumb_path(thumbs, video_path, cid.as_deref());
            VideoMeta {
                path: video_path.to_path_buf(),
                content_id: cid.clone(),
                taken,
                thumbnail: thumb.is_file().then_some(thumb),
                ..Default::default()
            }
        };
        edit(&mut meta);
        meta.path = video_path.to_path_buf();
        if meta.content_id.is_none() {
            meta.content_id = cid;
        }
        items.push(meta.clone());
        Ok(meta)
    })
}

/// Updates cached metadata (notes, favourite, etc.) for `video_path` and saves the index durably.
pub fn update_video_meta(video_path: &Path, edit: impl FnOnce(&mut VideoMeta)) -> anyhow::Result<VideoMeta> {
    update_video_meta_at(&index_file(), &cache_root().join("thumbs"), video_path, edit)
}

fn is_windows_reserved_name(stem: &str) -> bool {
    let base = stem.split('.').next().unwrap_or(stem).trim_end_matches(' ');
    let upper = base.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL"
            | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9"
            | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
    )
}

fn validate_video_stem(new_stem: &str) -> anyhow::Result<String> {
    let trimmed = new_stem.trim().trim_end_matches(".mp4").trim_end_matches(".MP4").trim();
    anyhow::ensure!(!trimmed.is_empty(), "{}", tr("Enter a name for the video."));
    anyhow::ensure!(
        !trimmed.contains('/') && !trimmed.contains('\\') && !trimmed.contains("..") && !trimmed.chars().any(|c| c.is_control()),
        "{}",
        tr("Video names cannot include folder separators or reserved device names.")
    );
    anyhow::ensure!(
        !is_windows_reserved_name(trimmed),
        "{}",
        tr("Video names cannot include folder separators or reserved device names.")
    );
    let clean = orbiters_core::safe_file_name(trimmed).trim_end_matches(['.', ' ']).to_string();
    anyhow::ensure!(!clean.is_empty() && clean != "." && clean != "..", "{}", tr("Enter a name for the video."));
    anyhow::ensure!(
        !is_windows_reserved_name(&clean),
        "{}",
        tr("Video names cannot include folder separators or reserved device names.")
    );
    Ok(clean)
}

/// Atomically renames `src` to `dst` without ever replacing an existing destination file.
fn move_file_no_replace(src: &Path, dst: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use windows::core::HSTRING;
        use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS};
        use windows::Win32::Storage::FileSystem::MoveFileW;
        let from = HSTRING::from(src.as_os_str());
        let to = HSTRING::from(dst.as_os_str());
        unsafe { MoveFileW(&from, &to) }.map_err(|e| {
            if e.code() == ERROR_ALREADY_EXISTS.to_hresult() || e.code() == ERROR_FILE_EXISTS.to_hresult() {
                std::io::Error::new(std::io::ErrorKind::AlreadyExists, e)
            } else {
                std::io::Error::other(e)
            }
        })
    }
    #[cfg(not(windows))]
    {
        // `hard_link` fails atomically with AlreadyExists if `dst` already exists, never overwriting.
        std::fs::hard_link(src, dst)?;
        if let Err(e) = std::fs::remove_file(src) {
            let _ = std::fs::remove_file(dst);
            return Err(e);
        }
        Ok(())
    }
}

fn rename_video_with_hook(
    index: &Path,
    thumbs: &Path,
    video_path: &Path,
    new_stem: &str,
    before_move: impl FnOnce(&Path),
) -> anyhow::Result<PathBuf> {
    let clean = validate_video_stem(new_stem)?;
    let dir = video_path.parent().ok_or_else(|| anyhow::anyhow!("{}", tr("Could not find the video's folder.")))?;
    let dest = dir.join(format!("{clean}.mp4"));
    if dest.to_string_lossy().eq_ignore_ascii_case(&video_path.to_string_lossy()) {
        return Ok(video_path.to_path_buf());
    }
    let cid = file_fingerprint(video_path);
    before_move(&dest);
    move_file_no_replace(video_path, &dest).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            anyhow::anyhow!("{}", tr("A video with that name already exists in this folder."))
        } else {
            anyhow::Error::from(e)
        }
    })?;

    let old_thumb = thumb_path_in(thumbs, video_path);
    let new_thumb = match cid.as_deref() {
        Some(c) => thumb_path_for_id(thumbs, c),
        None => thumb_path_in(thumbs, &dest),
    };
    if old_thumb.is_file() && old_thumb != new_thumb && !new_thumb.is_file() {
        let _ = std::fs::rename(&old_thumb, &new_thumb);
    }

    let _ = mutate_index_at(index, |items| {
        if let Some(pos) = find_entry_pos(items, video_path, cid.as_deref()) {
            let m = &mut items[pos];
            m.path = dest.clone();
            if m.content_id.is_none() {
                m.content_id = cid.clone();
            }
            if new_thumb.is_file() {
                m.thumbnail = Some(new_thumb.clone());
            }
        }
        Ok(())
    });
    Ok(dest)
}

fn rename_video_at(index: &Path, thumbs: &Path, video_path: &Path, new_stem: &str) -> anyhow::Result<PathBuf> {
    rename_video_with_hook(index, thumbs, video_path, new_stem, |_| {})
}

/// Renames `video_path` in place (sanitizing the name, preserving `.mp4`, migrating its cached metadata and thumbnail).
pub fn rename_video(video_path: &Path, new_stem: &str) -> anyhow::Result<PathBuf> {
    rename_video_at(&index_file(), &cache_root().join("thumbs"), video_path, new_stem)
}

fn delete_video_with_recycler(
    index: &Path,
    thumbs: &Path,
    video_path: &Path,
    recycle: impl FnOnce(&Path) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let cid = file_fingerprint(video_path);
    if video_path.exists() {
        recycle(video_path).map_err(|e| anyhow::anyhow!("{}", tr!("Could not move video to Recycle Bin: {error}", error = e)))?;
    }
    let path_thumb = thumb_path_in(thumbs, video_path);
    let _ = std::fs::remove_file(&path_thumb);
    if let Some(c) = cid.as_deref() {
        let _ = std::fs::remove_file(thumb_path_for_id(thumbs, c));
    }
    let _ = mutate_index_at(index, |items| {
        if let Some(pos) = find_entry_pos(items, video_path, cid.as_deref()) {
            items.remove(pos);
        }
        Ok(())
    });
    Ok(())
}

/// Moves `video_path` to the system Trash / Recycle Bin and cleans up cached metadata/thumbnail.
/// Never falls back to permanent deletion: if the Recycle Bin refuses the file, the file and its metadata stay intact.
pub fn delete_video(video_path: &Path) -> anyhow::Result<()> {
    delete_video_with_recycler(&index_file(), &cache_root().join("thumbs"), video_path, recycle)
}

/// Moves `path` (a file or a folder) to the Recycle Bin or the Trash, and refuses rather than deleting it for good.
///
/// Windows' shell deletes outright, silently when asked for no UI and reporting success, wherever it cannot recycle: a
/// folder on a network share or NAS, many USB drives, a drive whose Recycle Bin is turned off, a file larger than the
/// bin holds (measured 2026-12-10: a `\\localhost\C$` path with the `trash` crate's flags was gone, not in the bin). So
/// the operation is watched item by item and stopped before any item Windows would not recycle.
pub fn recycle(path: &Path) -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        recycle_win::recycle(path)
    }
    #[cfg(target_os = "macos")]
    {
        // The file manager API, not the `trash` crate's default (it scripts the Finder): it fails where there is no Trash.
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        let mut bin = trash::TrashContext::default();
        bin.set_delete_method(DeleteMethod::NsFileManager);
        bin.delete(path).map_err(|e| anyhow::anyhow!("{e}"))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        // The freedesktop Trash moves or fails: it never deletes.
        trash::delete(path).map_err(|e| anyhow::anyhow!("{e}"))
    }
}

#[cfg(windows)]
mod recycle_win {
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use windows::core::{implement, Ref, HRESULT, HSTRING, PCWSTR};
    use windows::Win32::Foundation::E_ABORT;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    use windows::Win32::UI::Shell::{
        FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem, SHCreateItemFromParsingName, FOFX_EARLYFAILURE,
        FOF_ALLOWUNDO, FOF_NO_UI, TSF_DELETE_RECYCLE_IF_POSSIBLE,
    };

    /// Lets an item go only when the shell says it will be recycled (`TSF_DELETE_RECYCLE_IF_POSSIBLE` in `PreDeleteItem`);
    /// any other delete is aborted before it happens.
    #[implement(IFileOperationProgressSink)]
    struct OnlyRecycle(Arc<AtomicBool>);

    #[allow(non_snake_case)]
    impl IFileOperationProgressSink_Impl for OnlyRecycle_Impl {
        fn StartOperations(&self) -> windows::core::Result<()> {
            Ok(())
        }
        fn FinishOperations(&self, _hr: HRESULT) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreRenameItem(&self, _f: u32, _i: Ref<IShellItem>, _n: &PCWSTR) -> windows::core::Result<()> {
            Ok(())
        }
        fn PostRenameItem(&self, _f: u32, _i: Ref<IShellItem>, _n: &PCWSTR, _hr: HRESULT, _new: Ref<IShellItem>) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreMoveItem(&self, _f: u32, _i: Ref<IShellItem>, _d: Ref<IShellItem>, _n: &PCWSTR) -> windows::core::Result<()> {
            Ok(())
        }
        fn PostMoveItem(&self, _f: u32, _i: Ref<IShellItem>, _d: Ref<IShellItem>, _n: &PCWSTR, _hr: HRESULT, _new: Ref<IShellItem>) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreCopyItem(&self, _f: u32, _i: Ref<IShellItem>, _d: Ref<IShellItem>, _n: &PCWSTR) -> windows::core::Result<()> {
            Ok(())
        }
        fn PostCopyItem(&self, _f: u32, _i: Ref<IShellItem>, _d: Ref<IShellItem>, _n: &PCWSTR, _hr: HRESULT, _new: Ref<IShellItem>) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreDeleteItem(&self, flags: u32, _item: Ref<IShellItem>) -> windows::core::Result<()> {
            if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
                self.0.store(true, Ordering::Release);
                return Err(E_ABORT.into());
            }
            Ok(())
        }
        fn PostDeleteItem(&self, _f: u32, _i: Ref<IShellItem>, _hr: HRESULT, _new: Ref<IShellItem>) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreNewItem(&self, _f: u32, _d: Ref<IShellItem>, _n: &PCWSTR) -> windows::core::Result<()> {
            Ok(())
        }
        fn PostNewItem(&self, _f: u32, _d: Ref<IShellItem>, _n: &PCWSTR, _t: &PCWSTR, _a: u32, _hr: HRESULT, _new: Ref<IShellItem>) -> windows::core::Result<()> {
            Ok(())
        }
        fn UpdateProgress(&self, _total: u32, _done: u32) -> windows::core::Result<()> {
            Ok(())
        }
        fn ResetTimer(&self) -> windows::core::Result<()> {
            Ok(())
        }
        fn PauseTimer(&self) -> windows::core::Result<()> {
            Ok(())
        }
        fn ResumeTimer(&self) -> windows::core::Result<()> {
            Ok(())
        }
    }

    pub(super) fn recycle(path: &Path) -> anyhow::Result<()> {
        let path = std::path::absolute(path)?;
        // The shell's file operation wants a single-threaded apartment of its own: on a thread of its own, whatever the
        // caller's thread has made of COM already.
        std::thread::scope(|s| s.spawn(|| recycle_on_this_thread(&path)).join().unwrap_or_else(|_| Err(anyhow::anyhow!("recycle thread panicked")))) // i18n: not shown
    }

    fn recycle_on_this_thread(path: &Path) -> anyhow::Result<()> {
        unsafe {
            let inited = CoInitializeEx(None, COINIT(COINIT_APARTMENTTHREADED.0 | COINIT_DISABLE_OLE1DDE.0)).is_ok();
            let result = (|| -> anyhow::Result<()> {
                let refused = Arc::new(AtomicBool::new(false));
                let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
                op.SetOperationFlags(FOF_NO_UI | FOF_ALLOWUNDO | FOFX_EARLYFAILURE)?;
                let sink: IFileOperationProgressSink = OnlyRecycle(refused.clone()).into();
                let cookie = op.Advise(&sink)?;
                let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)?;
                op.DeleteItem(&item, None)?;
                let performed = op.PerformOperations();
                let _ = op.Unadvise(cookie);
                if refused.load(Ordering::Acquire) {
                    anyhow::bail!("{}", orbiters_i18n::tr("This folder has no Recycle Bin, or the file is too large for it, so nothing was deleted."));
                }
                performed?;
                if op.GetAnyOperationsAborted()?.as_bool() {
                    anyhow::bail!("{}", orbiters_i18n::tr("Windows stopped the move to the Recycle Bin, so nothing was deleted."));
                }
                Ok(())
            })();
            if inited {
                CoUninitialize();
            }
            result
        }
    }
}

fn remember_edited_video_at(
    index: &Path,
    thumbs: &Path,
    source: &Path,
    edited: &orbiters_video::edit::VideoEditResult,
) -> VideoMeta {
    let base = meta_for_at(index, source).unwrap_or_default();
    let cid = file_fingerprint(&edited.path);
    let thumb = ensure_thumbnail_in(thumbs, &edited.path, cid.as_deref());
    let taken = std::fs::metadata(&edited.path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or_else(orbiters_core::visited::now);
    let meta = VideoMeta {
        path: edited.path.clone(),
        content_id: cid,
        world_id: base.world_id,
        world_name: base.world_name,
        instance: base.instance,
        taken,
        duration_s: edited.duration_s,
        width: edited.width,
        height: edited.height,
        thumbnail: thumb,
        people: base.people,
        notes: base.notes,
        favorite: base.favorite,
    };
    let _ = remember_video_at(index, meta.clone());
    meta
}

/// Registers an edited/trimmed/cropped video copy in the index off the UI thread, inheriting world, instance,
/// people, notes, and favourite from `source`.
pub fn remember_edited_video(source: &Path, edited: &orbiters_video::edit::VideoEditResult) -> VideoMeta {
    remember_edited_video_at(&index_file(), &cache_root().join("thumbs"), source, edited)
}

fn scan_videos_at(index: &Path, thumbs: &Path, dir: &Path) -> Vec<VideoMeta> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let items = load_index_at(index);
    // Same rule as `find_entry_pos`: the entry recorded at a file's path first; content only finds an entry that is no
    // longer at its own path (moved or renamed outside the app), so identical copies never share one note. Whether an
    // entry is still at its path is only read for the content a scanned file actually has.
    let mut by_cid: HashMap<String, Vec<VideoMeta>> = HashMap::new();
    let mut by_path: HashMap<String, VideoMeta> = HashMap::new();
    for mut m in items {
        if !POSTER_VERSION.is_empty() && m.thumbnail.as_ref().is_some_and(|p| p.parent() == Some(thumbs)
            && p.file_name().is_some_and(|n| !n.to_string_lossy().starts_with(POSTER_VERSION))) {
            m.thumbnail = None;
        }
        if let Some(cid) = &m.content_id {
            by_cid.entry(cid.clone()).or_default().push(m.clone());
        }
        by_path.insert(m.path.to_string_lossy().to_lowercase(), m);
    }
    let mut out = Vec::new();
    for entry in read.flatten() {
        let path = entry.path();
        if !path.is_file() || !orbiters_video::is_finished_video(&path) {
            continue;
        }
        let cid = known_fingerprint(&path);
        let key = path.to_string_lossy().to_lowercase();
        if let Some(mut meta) = by_path.get(&key).cloned() {
            // Only reuse a path-matched entry when its stored content_id is absent or matches this file!
            let compatible = match (meta.content_id.as_deref(), cid.as_deref()) {
                (Some(a), Some(b)) => a == b,
                _ => true,
            };
            if compatible {
                meta.path = path;
                if meta.content_id.is_none() {
                    meta.content_id = cid;
                }
                out.push(meta);
                continue;
            }
        }
        if let Some(ref c) = cid {
            let gone = by_cid.get_mut(c).and_then(|list| {
                let i = list.iter().position(|m| !still_at_its_path(m))?;
                Some(list.remove(i))
            });
            if let Some(mut meta) = gone {
                meta.path = path.clone();
                if meta.thumbnail.as_ref().is_none_or(|t| !t.is_file()) {
                    let candidate = resolve_thumb_path(thumbs, &path, Some(c));
                    meta.thumbnail = candidate.is_file().then_some(candidate);
                }
                out.push(meta);
                continue;
            }
        }
        let taken = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let thumb = resolve_thumb_path(thumbs, &path, cid.as_deref());
        out.push(VideoMeta {
            path,
            content_id: cid,
            world_id: String::new(),
            world_name: String::new(),
            instance: None,
            taken,
            duration_s: 0.0,
            width: 0,
            height: 0,
            thumbnail: thumb.is_file().then_some(thumb),
            people: Vec::new(),
            notes: String::new(),
            favorite: false,
        });
    }
    out.sort_by_key(|m| std::cmp::Reverse(m.taken));
    out
}

/// Voices that could not be put into their videos and stay beside them (batch 1246), to be said once ([`Controller::say_voices_beside`]).
static VOICES_BESIDE: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// A recording interrupted mid-way (the app or the computer stopped) still plays: it is published under its name first,
/// so it is listed with the others (REC-06).
pub fn recover_interrupted(dir: &Path) {
    for recovered in orbiters_video::recover_interrupted_recordings(dir) {
        log_info!("video recovered after an interruption: {}", recovered.display()); // i18n: not shown (a log's line)
        VOICES_BESIDE.locked().extend(orbiters_video::voice_beside(&recovered));
    }
}

/// Lists all `.mp4` videos in `dir`, merged with cached metadata (world, duration, dimensions, thumbnail).
pub fn scan_videos(dir: &Path) -> Vec<VideoMeta> {
    recover_interrupted(dir);
    let mut found = {
        let _g = INDEX_MUTEX.locked();
        scan_videos_at(&index_file(), &cache_root().join("thumbs"), dir)
    };
    if LISTING_COMPLETES || (cfg!(windows) && found.iter().any(|v| v.thumbnail.is_none())) {
        complete_listed_at(&index_file(), &cache_root().join("thumbs"), &mut found);
    }
    found
}

/// Whether every listing checks for missing video metadata. Windows also repairs stale posters on demand.
/// This makes what a video lacks (its thumbnail, its length and size). Where videos are recorded here, the recorder made them when
/// each one finished (`start_video_recording`'s end); where they are only played (a Mac: [`orbiters_video::can_play`] without
/// `HERE.video_recording`), every video came from elsewhere and nothing else would.
const LISTING_COMPLETES: bool = orbiters_video::can_play() && !orbiters_core::here::HERE.video_recording;

/// The most videos one listing completes. Each completed one is kept in the index, which changes [`folder_revision`]: the list is read again, and the
/// next ones are made then, so a folder of many videos shows its newest first instead of waiting for all of them.
const COMPLETED_PER_LISTING: usize = 12;

/// Makes the thumbnail, length and size of the listed videos (newest first, as listed) that have none, keeps them in the index at `index`, and puts
/// them in `videos`. A video that cannot be read keeps what it had: it shows as a video without a picture, and its viewer says why.
fn complete_listed_at(index: &Path, thumbs: &Path, videos: &mut [VideoMeta]) {
    let mut made = Vec::new();
    for v in videos.iter_mut() {
        if made.len() >= COMPLETED_PER_LISTING {
            break;
        }
        let no_thumbnail = v.thumbnail.as_ref().is_none_or(|t| !t.is_file());
        let no_length = v.duration_s <= 0.0 || v.width == 0 || v.height == 0;
        if !no_thumbnail && !no_length {
            continue;
        }
        let mut changed = false;
        if no_length {
            // A recovered recording can be hours long. Read only the index.
            #[cfg(any(windows, target_os = "macos"))]
            let info = orbiters_video::probe::probe_mp4_header(&v.path);
            #[cfg(not(any(windows, target_os = "macos")))]
            let info = orbiters_video::probe_mp4(&v.path);
            if let Some(info) = info.ok().filter(|i| i.duration_s > 0.0 && i.width > 0 && i.height > 0) {
                (v.duration_s, v.width, v.height) = (info.duration_s, info.width, info.height);
                changed = true;
            }
        }
        if no_thumbnail {
            if let Some(thumb) = ensure_thumbnail_in(thumbs, &v.path, v.content_id.as_deref()) {
                v.thumbnail = Some(thumb);
                changed = true;
            }
        }
        if changed {
            made.push(v.clone());
        }
    }
    if made.is_empty() {
        return;
    }
    mutate_index_at(index, |items| {
        for meta in made {
            match find_entry_pos(items, &meta.path, meta.content_id.as_deref()) {
                // What the index knew of it (a note, a world) stays: only what was made is added.
                Some(pos) => {
                    let kept = &mut items[pos];
                    (kept.duration_s, kept.width, kept.height) = (meta.duration_s, meta.width, meta.height);
                    kept.thumbnail = meta.thumbnail;
                    kept.content_id = kept.content_id.take().or(meta.content_id);
                }
                None => items.push(meta),
            }
        }
        Ok(())
    })
    .or_log("video index could not be saved");
}

/// A hash of the videos folder (file names, mtimes, sizes) so Photos & captures notices new or deleted `.mp4` files.
pub fn folder_revision(dir: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_file() || !orbiters_video::is_finished_video(&p) {
                return None;
            }
            let m = e.metadata().ok()?;
            Some((p, m.modified().ok(), m.len()))
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files.hash(&mut hasher);
    index_revision().hash(&mut hasher);
    hasher.finish()
}

pub(super) fn has_live_spout_camera(preferred: &str) -> bool {
    #[cfg(any(windows, target_os = "macos"))]
    {
        let senders = orbiters_spout::list_senders();
        orbiters_core::video::camera_sender(senders.iter().map(String::as_str), preferred).is_some()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = preferred;
        false
    }
}

/// Decides which video source to use (or whether to refuse in VR when no camera is out).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VideoStartPlan {
    /// Record VRChat's Stream Camera via Spout (auto-switching to Stream over OSC if needed).
    SpoutCamera,
    /// Record VRChat's desktop window client area via single-window WGC (no camera open on desktop).
    DesktopWindow,
    /// In VR with VRChat's camera closed: bring out nothing, tell the player to open VRChat's camera first.
    NeedCameraInVr,
}

fn plan_video_start(from_vr: bool, camera_open_said: Option<bool>, spout_live: bool, desktop_panel_recent: bool) -> VideoStartPlan {
    let open = camera_open_said.unwrap_or(spout_live || desktop_panel_recent);
    if open {
        VideoStartPlan::SpoutCamera
    } else if from_vr {
        VideoStartPlan::NeedCameraInVr
    } else {
        VideoStartPlan::DesktopWindow
    }
}

/// Where a first-person video reads what the player sees (batch 1214).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ViewPlan {
    /// VRChat's window alone: the game, on a screen; in a headset, the eye VRChat mirrors to its window, without any overlay.
    GameWindow,
    /// On a screen, with N4N0's panels: VRChat's part of its monitor, what lies over the game included.
    Screen,
    /// In a headset, with N4N0's menus: SteamVR's picture of the eye, overlays included.
    HeadsetEye,
}

fn plan_view(in_vr: bool, with_menus: bool) -> ViewPlan {
    match (in_vr, with_menus) {
        (_, false) => ViewPlan::GameWindow,
        (false, true) => ViewPlan::Screen,
        (true, true) => ViewPlan::HeadsetEye,
    }
}

/// Why a video started now would have nothing to show it, so it must not start (REC-07): in the headset, the capsule and the
/// camera's tiles are SteamVR overlays, which the person turned off. On the desktop the badge's process is started for it
/// ([`crate::overlay::orbit::desktop_badge_wanted`]).
fn nothing_shows_it(snap: &crate::state::Snapshot, in_vr: bool) -> Option<&'static str> {
    (in_vr && !snap.settings.steamvr_overlay).then(|| tr("To record in the headset, turn on SteamVR dashboard tab in Settings: it shows the recording there."))
}

impl Controller {
    /// Why a video asked for was not recorded, for the panels to say where it was asked: each one, the same words again too.
    fn video_refused(&self, why: &str) {
        self.update(|s| s.video_refused = crate::state::VideoRefused { n: s.video_refused.n.wrapping_add(1), why: why.to_owned() });
    }

    /// Emits a user-fixable pre-start notice (never `"Could not save video"`, never error-level),
    /// deduplicating identical rapid repeats within 3 seconds.
    fn notify_video_start_issue(&self, active: &mut ActiveVideo, kind: NoticeKind, message: impl Into<String>) {
        let message = message.into();
        self.video_refused(&message);
        let now = Instant::now();
        if active.last_refusal.as_ref().is_some_and(|(prev, at)| *prev == message && now.duration_since(*at) < Duration::from_secs(3)) {
            return;
        }
        active.last_refusal = Some((message.clone(), now));
        self.notify(kind, message);
    }

    pub fn start_video_recording(self: &Shared, from_vr: bool, from_tools: bool) {
        let mut active = self.video_rec.locked();
        if !orbiters_video::can_record() || active.shutdown || active.control.is_some() {
            return;
        }
        let snap = self.view();
        let game = match VideoGame::find(self, &snap, true) {
            Ok(game) => game,
            Err(reason) => {
                let msg = if from_vr && snap.vrchat.pid.is_none() { tr("Open VRChat's camera first to record a video.") } else { tr(reason) };
                self.notify_video_start_issue(&mut active, NoticeKind::Info, msg);
                return;
            }
        };
        // In VR the desktop's panels do not run (`overlay::orbit::wanted_on_desktop`), so nothing on the desktop can show a
        // recording's badge, and a recording nobody shows never starts: a press from the window is shown, and counted as
        // seen, in VR, by the camera's Video tile (with the camera closed: the notice to open it, as a press in VR gets).
        let from_vr = game.window.is_none() && (from_vr || (snap.steamvr.running && !snap.n4n0.desktop_mode));
        if let Some(why) = nothing_shows_it(&snap, from_vr) {
            self.notify_video_start_issue(&mut active, NoticeKind::Info, why);
            return;
        }
        let now = orbiters_core::clock::now_ns();
        let desktop_panel_recent = snap.orbit.camera_panel_seen_ns.is_some_and(|seen| now.saturating_sub(seen) < 2_000_000_000);
        let camera_only = game.window.is_some();
        let spout_live = camera_only || has_live_spout_camera(&snap.settings.spout_sender);
        let plan = plan_video_start(from_vr || camera_only, snap.camera_open_said, spout_live, desktop_panel_recent);
        let (target, window_mode) = match plan {
            VideoStartPlan::NeedCameraInVr => {
                self.notify_video_start_issue(&mut active, NoticeKind::Info, tr("Open VRChat's camera first to record a video."));
                return;
            }
            VideoStartPlan::SpoutCamera => (orbiters_video::VideoTarget::SpoutCamera, false),
            VideoStartPlan::DesktopWindow => (orbiters_video::VideoTarget::DesktopWindow { hwnd: None }, true),
        };
        let status = VideoRecStatus {
            session: now,
            from_vr,
            mic: snap.settings.video.microphone,
            mic_track: snap.settings.video.microphone,
            guide: snap.settings.video.framing,
            window_mode,
            desktop_badge: camera_only || window_mode || (!from_vr && from_tools),
            // In the headset with the camera's tiles off there is no Video tile: the capsule at the top of the view shows it.
            capsule: from_vr && !snap.settings.orbit.camera_tiles,
            state: VideoRecState::Starting,
            ..Default::default()
        };
        self.launch_video(&mut active, &snap, game, target, status);
    }

    /// One press of "Record 1st person video" (Photos & captures, the overlay's record button): what the player sees, to a video,
    /// or, while a video records, its stop (batch 1214). On a screen it is VRChat's window ([`ViewPlan`]); in a headset the
    /// eye. N4N0's menus are in it when the person chose so (`first_person_menus`). It is shown while it records, as every
    /// video is: on a screen by the floating badge, in a headset by the capsule at the top of the view; nothing shows it, it stops.
    ///
    /// It only ever starts one: a press that arrives while a video records (a stale "Record" from a surface that had not yet
    /// heard of it) does nothing. Its stop is [`Controller::stop_video_session`], which names the video it stops (REC-05).
    pub fn start_view_video(self: &Shared, from_vr: bool) {
        let mut active = self.video_rec.locked();
        if !orbiters_video::can_record() || active.shutdown || active.control.is_some() {
            return;
        }
        let snap = self.view();
        let game = match VideoGame::find(self, &snap, false) {
            Ok(game) => game,
            Err(reason) => {
                self.notify_video_start_issue(&mut active, NoticeKind::Info, tr(reason));
                return;
            }
        };
        // In a headset the desktop's panels do not run: what shows the recording is the capsule in the headset, whichever side the
        // press came from (as for VRChat's camera's videos, `start_video_recording`).
        let in_vr = game.window.is_none() && (from_vr || (snap.steamvr.running && !snap.n4n0.desktop_mode));
        if let Some(why) = nothing_shows_it(&snap, in_vr) {
            self.notify_video_start_issue(&mut active, NoticeKind::Info, why);
            return;
        }
        let with_menus = snap.settings.video.first_person_menus;
        let target = match plan_view(in_vr, with_menus) {
            ViewPlan::GameWindow => orbiters_video::VideoTarget::DesktopWindow { hwnd: game.window },
            ViewPlan::Screen => orbiters_video::VideoTarget::DesktopScreen { hwnd: game.window },
            ViewPlan::HeadsetEye => orbiters_video::VideoTarget::HeadsetEye,
        };
        let status = VideoRecStatus {
            session: orbiters_core::clock::now_ns(),
            from_vr: in_vr,
            mic: snap.settings.video.microphone,
            mic_track: snap.settings.video.microphone,
            guide: snap.settings.video.framing,
            // Our desktop windows keep out of the picture only when it is to be the game alone.
            window_mode: !in_vr && !with_menus,
            desktop_badge: !in_vr,
            first_person: true,
            with_menus,
            state: VideoRecState::Starting,
            ..Default::default()
        };
        self.launch_video(&mut active, &snap, game, target, status);
    }

    /// Starts the recording worker for `target`, its state `status` (Starting): it records once what shows it says so.
    fn launch_video(self: &Shared, active: &mut ActiveVideo, snap: &Snapshot, game: VideoGame, target: orbiters_video::VideoTarget, mut status: VideoRecStatus) {
        // Note: do NOT clear `active.last_refusal` here (a retrying identical worker refusal within 3 s must stay deduplicated
        // until a recording actually starts or the refusal cause changes) and do NOT perform disk-space IO under `video_rec` mutex.
        let settings = snap.settings.video.clone();
        #[cfg(not(target_os = "macos"))]
        let world = snap.vrchat.world.clone();
        #[cfg(target_os = "macos")]
        let world = self.mac_world();
        let taken = orbiters_core::visited::now();
        let session = status.session;
        let preferred_spout = snap.settings.spout_sender.clone();
        let config = orbiters_video::RecordConfig {
            world_name: world.world_name.clone().unwrap_or_default(),
            settings,
            vrchat_pid: game.owner,
            spout_sender: preferred_spout.clone(),
            mic_id: Some(snap.settings.performance.mic_device.clone()).filter(|id| !id.is_empty()),
            target,
        };
        let control = Arc::new(orbiters_video::RecordingControl::default());
        if !snap.settings.video.microphone_told {
            tell_first(&mut status, &control);
        }
        let start_wait = if status.desktop_badge && !crate::panels_wanted::wanted_on_desktop(snap) { Duration::from_secs(10) } else { Duration::from_secs(3) };
        active.line_since = None;
        active.control = Some(control.clone());
        active.game = Some(game.clone());
        self.update(|s| s.video_rec = status);
        let ctl = self.clone();
        let worker = std::thread::Builder::new().name("video-record".into()).spawn(move || {
            let _session = VideoSessionGuard(ctl.clone());
            let mut stream_guard = CameraStreamGuard { ctl: ctl.clone(), active: false };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // Preflight disk space off the controller mutex so unavailable/slow storage never stalls the caller.
                if control.stopped() {
                    return Ok(());
                }
                if let Err(e) = orbiters_video::check_disk_space(&config.settings.dir) {
                    if control.stopped() {
                        return Ok(());
                    }
                    return Err(if orbiters_video::is_start_condition_error(&e) {
                        e
                    } else {
                        anyhow::Error::new(orbiters_video::StartConditionError(format!("{e:#}")))
                    });
                }

                // Capture starts only once the originating overlay has shown Starting (a desktop process that had to start for its
                // badge gets longer: it starts its window first).
                let start = Instant::now();
                while !control.visible(orbiters_core::clock::now_ns()) {
                    if control.stopped() {
                        return Ok(());
                    }
                    if start.elapsed() >= start_wait {
                        return Err(anyhow::Error::new(orbiters_video::StartConditionError(tr("Video recording did not start in time.").into())));
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }

                // Point 1 / A: Camera out in ANY mode (Photo, Stream without Spout, Multi-layer, Drone, etc.) ->
                // switch VRChat's camera to Stream with Spout Stream on over OSC via the single shared camera stream
                // owner, wait a bounded time for VRChat's Spout sender to appear, and restore exact prior settings on exit.
                if target == orbiters_video::VideoTarget::SpoutCamera {
                    let lease = ctl.acquire_video_stream(&game, &control, &preferred_spout);
                    if lease.acquired {
                        stream_guard.active = true;
                        if lease.switched {
                            ctl.update(|s| {
                                if s.video_rec.session == session {
                                    s.video_rec.switched_stream = true;
                                }
                            });
                            ctl.notify(NoticeKind::Info, tr("Turning on VRChat's camera stream for this recording."));
                        }
                        if !has_live_spout_camera(&preferred_spout) {
                            // Wait up to 4 s for VRChat's Spout sender to appear; re-assert Streaming=true once at 1.2 s
                            // in case VRChat was still settling after leaving Photo/Multi-layer/Drone mode.
                            let switch_started = Instant::now();
                            let mut reasserted = false;
                            while switch_started.elapsed() < Duration::from_secs(4) && !has_live_spout_camera(&preferred_spout) {
                                if control.stopped() || !control.visible(orbiters_core::clock::now_ns()) {
                                    return Ok(());
                                }
                                if !reasserted && switch_started.elapsed() >= Duration::from_millis(1_200) {
                                    reasserted = true;
                                    ctl.assert_camera_streaming();
                                }
                                std::thread::sleep(Duration::from_millis(40));
                            }
                        }
                    } else if ctl.view().camera_open_said == Some(false) {
                        return Err(anyhow::Error::new(orbiters_video::StartConditionError(
                            tr("Open VRChat's camera first to record a video.").into(),
                        )));
                    } else {
                        return Err(anyhow::Error::new(orbiters_video::StartConditionError(
                            tr("Turn on OSC in VRChat, or set its camera to Stream with Spout Stream on, then press Video again.").into(),
                        )));
                    }
                }

                if control.stopped() || !control.visible(orbiters_core::clock::now_ns()) {
                    return Ok(());
                }
                if !game.current(&ctl, &ctl.view()) {
                    return Err(anyhow::Error::new(orbiters_video::StartConditionError(
                        tr("Video recording needs a single running VRChat game.").into(),
                    )));
                }
                let mut cleared_refusal = false;
                let mut mic_said: Option<String> = None;
                let result = game.record(ctl.clone(), config, control.clone(), |p| {
                    if !cleared_refusal {
                        cleared_refusal = true;
                        ctl.video_rec.locked().last_refusal = None;
                    }
                    let mic_missing = control.mic_missing().filter(|_| control.mic_on());
                    if let Some(why) = mic_missing.as_ref().filter(|why| mic_said.as_ref() != Some(why)) {
                        ctl.notify(NoticeKind::Warning, tr!("Your microphone is not recorded, the video goes on with VRChat's sound: {error}", error = why));
                        mic_said = Some(why.clone());
                    }
                    ctl.update(|s| {
                        if !control.stopped() && s.video_rec.state != VideoRecState::Stopping {
                            s.video_rec.state = VideoRecState::Recording;
                            s.video_rec.update_picture(p.seconds, p.picture_hidden);
                            s.video_rec.path = Some(p.path.to_owned());
                            s.video_rec.source = Some(p.source.into());
                            s.video_rec.no_game_sound = p.no_game_sound;
                            s.video_rec.mic_missing = mic_missing.is_some();
                        }
                    });
                })?;
                // Restore VRChat's camera immediately after capture ends (before thumbnail extraction).
                if stream_guard.active {
                    stream_guard.active = false;
                    ctl.release_camera_stream(STREAM_OWNER_VIDEO);
                }
                ctl.update(|s| s.video_rec.state = VideoRecState::Stopping);
                let thumb = ensure_thumbnail(&result.path);
                let mut people: Vec<String> = world.players.values().cloned().collect();
                people.sort();
                people.dedup();
                remember_video(VideoMeta {
                    path: result.path.clone(),
                    content_id: file_fingerprint(&result.path),
                    world_id: world.world_id.clone().unwrap_or_default(),
                    world_name: world.world_name.clone().unwrap_or_default(),
                    instance: world.instance.clone(),
                    taken,
                    duration_s: result.duration_s,
                    width: result.width,
                    height: result.height,
                    thumbnail: thumb,
                    people,
                    notes: String::new(),
                    favorite: false,
                });
                ctl.bump_library();
                use orbiters_video::StopReason;
                if result.audio_incomplete {
                    ctl.notify(NoticeKind::Warning, tr("Some requested audio was unavailable during this recording."));
                }
                if result.seek_degraded {
                    ctl.notify(NoticeKind::Warning, tr("The video is saved, but jumping to some points in it may land a little off."));
                }
                VOICES_BESIDE.locked().extend(orbiters_video::voice_beside(&result.path));
                ctl.say_voices_beside();
                match &result.stopped_reason {
                    StopReason::LowDisk => ctl.notify(NoticeKind::Warning, tr("Disk space is running low: video recording stopped and saved.")),
                    StopReason::Error(e) => ctl.notify(NoticeKind::Warning, tr!("Video recording ended early: {error}", error = e)),
                    _ => {}
                }
                let interrupted = !matches!(result.stopped_reason, StopReason::User);
                #[cfg(target_os = "macos")]
                let interrupted = interrupted || !control.stopped() || ctl.video_rec.locked().interrupted;
                ctl.push_notice(Notice::VideoSaved {
                    path: result.path,
                    duration_s: result.duration_s.round() as u64,
                    interrupted,
                });
                Ok::<_, anyhow::Error>(())
            }))
            .unwrap_or_else(|_| Err(anyhow::anyhow!("{}", tr("Video recording stopped unexpectedly."))));
            drop(stream_guard);
            if let Err(e) = result {
                if orbiters_video::is_cancelled_error(&e) {
                    // User stopped before the first frame: clean cancellation, never an error notice.
                } else if orbiters_video::is_start_condition_error(&e) {
                    // User-fixable pre-start condition: never report as "Could not save video" or an error log.
                    let mut active = ctl.video_rec.locked();
                    ctl.notify_video_start_issue(&mut active, NoticeKind::Info, format!("{e:#}"));
                } else {
                    let why = tr!("Could not save video: {error}", error = format!("{e:#}"));
                    ctl.video_refused(&why);
                    ctl.notify(NoticeKind::Error, why);
                }
            }
        });
        match worker {
            Ok(worker) => active.worker = Some(worker),
            Err(e) => {
                active.control = None;
                active.game = None;
                self.update(|s| s.video_rec = VideoRecStatus::default());
                self.notify(NoticeKind::Error, e.to_string());
            }
        }
    }

    pub fn video_indicator(self: &Shared, session: u64, shown_ns: u64) {
        let active = self.video_rec.locked();
        #[cfg(target_os = "macos")]
        let mut active = active;
        if let Some(control) = &active.control {
            let snap = self.view();
            if snap.video_rec.session == session {
                if shown_ns == 0 || !active.game.as_ref().is_some_and(|game| game.current(self, &snap)) {
                    #[cfg(target_os = "macos")]
                    let interrupted = !control.stopped();
                    control.stop();
                    #[cfg(target_os = "macos")]
                    { active.interrupted |= interrupted; }
                    self.update(|s| s.video_rec.state = VideoRecState::Stopping);
                } else {
                    control.shown(shown_ns.min(orbiters_core::clock::now_ns()));
                    self.line_on_screen(active);
                }
            }
        }
    }

    /// What shows the video is on the screen: once the line about the microphone was for [`LINE_FOR`], the person is told, and is listened to.
    fn line_on_screen(self: &Shared, mut active: std::sync::MutexGuard<'_, ActiveVideo>) {
        let snap = self.view();
        // (Turned off a moment ago: [`Controller::video_microphone`] is about to say so.)
        if !snap.video_rec.mic_waits || !snap.settings.video.microphone || active.line_since.get_or_insert_with(Instant::now).elapsed() < LINE_FOR {
            return;
        }
        if let Some(control) = &active.control {
            control.mic(true);
        }
        self.update(|s| s.video_rec.mic_waits = false);
        drop(active);
        self.patch_settings(&serde_json::json!({ "video": { "microphone_told": true } }));
    }

    /// Says, once each, which videos' voices could not be put into them, and where they are.
    pub(super) fn say_voices_beside(&self) {
        let voices = std::mem::take(&mut *VOICES_BESIDE.locked());
        for voice in voices {
            self.notify(NoticeKind::Warning, tr!("Your voice could not be added to this video, maybe because the disk is nearly full. It is saved beside the video: {path}", path = voice.display()));
        }
    }

    /// The person turned the videos' microphone on or off (batch 1246): the video recording now follows at once, where it has a track for it.
    pub(super) fn video_microphone(&self, on: bool) {
        let active = self.video_rec.locked();
        let Some(control) = active.control.as_ref().filter(|_| self.view().video_rec.mic_track) else { return };
        control.mic(on);
        self.update(|s| {
            s.video_rec.mic = on;
            s.video_rec.mic_missing = false;
            s.video_rec.mic_waits = false;
        });
    }

    pub fn stop_video_recording(&self) {
        if let Some(control) = &self.video_rec.locked().control {
            control.stop();
            self.update(|s| s.video_rec.state = VideoRecState::Stopping);
        }
    }

    /// The Stop a surface showed for the video `session`: it stops that video and nothing else. A Stop pressed after that
    /// video ended (another surface stopped it first, or it is being saved) does nothing, and never starts a new one (REC-05).
    pub fn stop_video_session(&self, session: u64) {
        let active = self.video_rec.locked();
        let Some(control) = &active.control else {
            return;
        };
        if session == 0 || self.view().video_rec.session != session {
            return;
        }
        control.stop();
        self.update(|s| {
            if s.video_rec.session == session {
                s.video_rec.state = VideoRecState::Stopping;
            }
        });
    }

    pub(super) fn stop_video_recording_now(&self) {
        let worker = {
            let mut active = self.video_rec.locked();
            active.shutdown = true;
            if let Some(control) = &active.control {
                control.stop();
            }
            active.worker.take()
        };
        if let Some(worker) = worker {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod mic_tests;

#[cfg(all(test, any(windows, target_os = "macos")))]
fn recv_osc(socket: &std::net::UdpSocket, for_time: Duration) -> Vec<(String, rosc::OscType)> {
    let until = Instant::now() + for_time;
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    while Instant::now() < until {
        if let Ok(n) = socket.recv(&mut buf) {
            if let Ok((_, rosc::OscPacket::Message(m))) = rosc::decoder::decode_udp(&buf[..n]) {
                out.push((m.addr, m.args[0].clone()));
            }
        }
    }
    out
}

/// Settings whose Videos folder is this test's own (batch 1214): a recording started with the defaults wrote into the test
/// process's one Videos folder, which the galleries of the tests beside it watch (an idle menu then drew again).
#[cfg(all(test, any(windows, target_os = "macos")))]
fn own_videos() -> orbiters_core::settings::Settings {
    let mut settings = orbiters_core::settings::Settings::default();
    settings.video.dir = orbiters_core::paths::local_data_root().join("video-rec-tests").join(uuid::Uuid::new_v4().to_string());
    // (No test listens to the computer's own microphone.)
    settings.video.microphone = false;
    settings
}

#[cfg(all(test, any(windows, target_os = "macos")))]
fn osc_controller() -> (Shared, std::net::UdpSocket) {
    let vrchat = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    vrchat.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let mut settings = own_videos();
    settings.osc.vrchat_port = vrchat.local_addr().unwrap().port();
    let ctl = Controller::new(settings);
    ctl.start_osc_with(false);
    ctl.update(|s| {
        s.vrchat.pid = Some(std::process::id());
        s.camera_open_said = Some(true);
    });
    (ctl, vrchat)
}

/// Videos played where nothing records them (a Mac), on a real video file: listed, completed once, kept.
#[cfg(test)]
pub(crate) mod listing_tests {
    use super::*;

    /// A 2-second 320x180 H.264/AAC MP4 (made with AVFoundation's writer: a dusk sky, a frame counter, a tone).
    pub(crate) fn fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/controller/testdata/dusk-320x180-2s.mp4")
    }

    /// Only where videos are played and not recorded does a listing make what a recorder would have.
    #[test]
    fn a_listing_completes_videos_only_where_nothing_records_them() {
        assert_eq!(LISTING_COMPLETES, orbiters_video::can_play() && !orbiters_core::here::HERE.video_recording);
        assert_eq!(LISTING_COMPLETES, cfg!(target_os = "macos"), "Windows records (its recorder makes them), Linux plays nothing yet");
    }

    /// A video copied into the videos folder (all of a Mac's are) is listed with a thumbnail made from it, its length and its size; they are kept
    /// in the index (a note already there stays), so the next listing makes nothing again. A video being written and a `.mov` are not listed.
    #[test]
    fn a_video_from_elsewhere_is_listed_with_its_thumbnail_and_length() {
        if !orbiters_video::can_play() {
            return;
        }
        let root = std::env::temp_dir().join(format!("orbiters-video-listed-{}", uuid::Uuid::new_v4()));
        let (vids, thumbs) = (root.join("videos"), root.join("thumbs"));
        std::fs::create_dir_all(&vids).unwrap();
        let index = root.join("index.json");
        let video = vids.join("2026-12-12 21-40 Dusk Hills.mp4");
        std::fs::copy(fixture(), &video).unwrap();
        std::fs::copy(fixture(), vids.join(".orbiters-recording-2026-12-12 Dusk Hills.mp4")).unwrap();
        std::fs::copy(fixture(), vids.join("2026-12-12 Dusk Hills.mov")).unwrap();
        remember_video_at(&index, VideoMeta { path: video.clone(), notes: "Kept note".into(), ..Default::default() }).unwrap();

        #[cfg(any(windows, target_os = "macos"))]
        {
            std::fs::create_dir_all(&thumbs).unwrap();
            let old = thumbs.join("cid-stale.png");
            std::fs::write(&old, b"wrong stride").unwrap();
            update_video_meta_at(&index, &thumbs, &video, |meta| meta.thumbnail = Some(old)).unwrap();
        }
        let mut listed = scan_videos_at(&index, &thumbs, &vids);
        assert_eq!(listed.len(), 1, "the finished .mp4 alone: {listed:?}");
        assert!(listed[0].thumbnail.is_none() && listed[0].duration_s == 0.0, "nothing made yet");
        complete_listed_at(&index, &thumbs, &mut listed);
        let made = &listed[0];
        assert!((made.duration_s - 2.0).abs() < 0.1, "its length: {}", made.duration_s);
        assert_eq!((made.width, made.height), (320, 180));
        let thumb = made.thumbnail.clone().expect("a thumbnail made from the video");
        let picture = image::open(&thumb).expect("a picture").to_rgba8();
        assert_eq!(picture.dimensions(), (320, 180));
        // The fixture's sky is blue at the top: a real frame, not a blank.
        let top = picture.get_pixel(160, 4);
        assert!(top[2] > top[0] && top[2] > 40, "the video's own picture: {top:?}");

        let again = scan_videos_at(&index, &thumbs, &vids);
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].thumbnail.as_ref(), Some(&thumb), "kept in the index");
        assert!((again[0].duration_s - 2.0).abs() < 0.1);
        assert_eq!(again[0].notes, "Kept note", "what the index knew of it stays");
        let before = std::fs::metadata(&index).unwrap().modified().unwrap();
        let mut again = again;
        complete_listed_at(&index, &thumbs, &mut again);
        assert_eq!(std::fs::metadata(&index).unwrap().modified().unwrap(), before, "a complete video is not written again");
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::controller::{CAMERA_MODE, CAMERA_STREAMING, STREAM_OWNER_CAPTURE, STREAM_OWNER_QR};

    /// Astra 1214 SOC-08: listing the videos again (a new picture elsewhere made the gallery read its list) reads no video
    /// that did not change; one that changed is read again.
    #[test]
    fn a_listing_again_reads_only_the_videos_that_changed() {
        let root = std::env::temp_dir().join(format!("orbiters-video-fp-{}", uuid::Uuid::new_v4()));
        let (vids, thumbs) = (root.join("videos"), root.join("thumbs"));
        std::fs::create_dir_all(&vids).unwrap();
        std::fs::create_dir_all(&thumbs).unwrap();
        let index = root.join("index.json");
        for i in 0..3 {
            std::fs::write(vids.join(format!("clip{i}.mp4")), vec![i as u8; 300 * 1024]).unwrap();
        }
        let read = || FINGERPRINTED.lock().unwrap().iter().filter(|p| p.starts_with(&vids)).count();
        assert_eq!(scan_videos_at(&index, &thumbs, &vids).len(), 3);
        assert_eq!(read(), 3);
        assert_eq!(scan_videos_at(&index, &thumbs, &vids).len(), 3);
        assert_eq!(read(), 3, "nothing changed: nothing read");
        std::fs::write(vids.join("clip1.mp4"), vec![9u8; 310 * 1024]).unwrap();
        let listed = scan_videos_at(&index, &thumbs, &vids);
        assert_eq!(read(), 4, "the one that changed");
        assert!(listed.iter().all(|m| m.content_id.is_some()));
        let _ = std::fs::remove_dir_all(&root);
    }
    use orbiters_core::osc::OscValue;

    #[test]
    fn ipc_overlay_stop_and_shutdown_during_start_leave_no_worker_or_camera_loan() {
        let ctl = Controller::new(own_videos());
        ctl.update(|s| { s.vrchat.pid = Some(std::process::id()); s.camera_open_said = Some(true); });
        ctl.start_video_recording(true, false);
        assert_eq!(ctl.view().video_rec.state, VideoRecState::Starting);
        let id = ctl.view().video_rec.session;
        ctl.start_video_recording(false, true);
        assert_eq!(ctl.view().video_rec.session, id);
        ctl.video_indicator(id.wrapping_add(1), orbiters_core::clock::now_ns());
        assert!(!ctl.video_rec.locked().control.as_ref().unwrap().visible(orbiters_core::clock::now_ns()));
        ctl.stop_video_recording();
        ctl.stop_video_recording_now();
        assert_eq!(ctl.view().video_rec.state, VideoRecState::Idle);
        assert!(ctl.video_rec.locked().worker.is_none());
        assert!(ctl.camera_stream_owners.locked().iter().all(|owner| !owner));
        ctl.start_video_recording(false, true);
        assert_eq!(ctl.view().video_rec.state, VideoRecState::Idle);
    }

    #[test]
    fn vr_without_camera_refuses_cleanly_and_touches_no_osc() {
        let (ctl, vrchat) = osc_controller();
        ctl.update(|s| s.camera_open_said = Some(false));
        ctl.start_video_recording(true, false);
        assert_eq!(ctl.view().video_rec.state, VideoRecState::Idle);
        assert!(recv_osc(&vrchat, Duration::from_millis(200)).is_empty(), "must never send OSC to open VRChat's camera");
        assert!(ctl.camera_stream_owners.locked().iter().all(|o| !o));
        let notices = ctl.take_notices();
        assert!(
            notices.iter().any(|n| matches!(n, Notice::Toast { message, .. } if message.contains("Open VRChat's camera first"))),
            "notices: {notices:?}"
        );
        ctl.shutdown();
    }

    /// In VR nothing on the desktop shows a recording's badge (its panels do not run), and a recording nobody shows never
    /// starts: live, a press from the window waited 3 s and said "Video recording did not start in time.", with the camera
    /// out as with it closed. It is shown in VR instead: with the camera out it starts as a press in VR does, with it
    /// closed it says to open the camera and sends VRChat nothing. With VRChat on the desktop beside SteamVR, the window
    /// is still recorded.
    #[test]
    fn a_press_from_the_window_in_vr_is_shown_in_vr() {
        let (ctl, _) = osc_controller();
        ctl.update(|s| s.steamvr.running = true);
        ctl.start_video_recording(false, true);
        let status = ctl.view().video_rec.clone();
        assert_eq!(status.state, VideoRecState::Starting);
        assert!(status.from_vr, "shown, and counted as seen, by the camera's Video tile in VR");
        assert!(!status.desktop_badge && !status.window_mode, "no badge on a desktop whose panels do not run");
        ctl.stop_video_recording_now();
        ctl.shutdown();

        let (ctl, vrchat) = osc_controller();
        ctl.update(|s| {
            s.steamvr.running = true;
            s.camera_open_said = Some(false);
        });
        ctl.start_video_recording(false, true);
        assert_eq!(ctl.view().video_rec.state, VideoRecState::Idle);
        assert!(recv_osc(&vrchat, Duration::from_millis(200)).is_empty(), "must never send OSC to open VRChat's camera");
        let notices = ctl.take_notices();
        assert!(
            notices.iter().any(|n| matches!(n, Notice::Toast { message, .. } if message.contains("Open VRChat's camera first"))),
            "notices: {notices:?}"
        );
        ctl.shutdown();

        let ctl = Controller::new(own_videos());
        ctl.update(|s| {
            s.vrchat.pid = Some(std::process::id());
            s.camera_open_said = Some(false);
            s.steamvr.running = true;
            s.n4n0.desktop_mode = true;
        });
        ctl.start_video_recording(false, true);
        assert!(ctl.view().video_rec.window_mode, "VRChat on the desktop: its window is recorded");
        ctl.stop_video_recording_now();
    }

    #[test]
    fn desktop_without_camera_selects_window_mode_and_touches_no_camera_owner() {
        let ctl = Controller::new(own_videos());
        ctl.update(|s| {
            s.vrchat.pid = Some(std::process::id());
            s.camera_open_said = Some(false);
        });
        ctl.start_video_recording(false, true);
        assert_eq!(ctl.view().video_rec.state, VideoRecState::Starting);
        assert!(ctl.view().video_rec.window_mode, "desktop with no camera out records the desktop window");
        assert!(ctl.camera_stream_owners.locked().iter().all(|o| !o));
        ctl.stop_video_recording_now();
        assert_eq!(ctl.view().video_rec.state, VideoRecState::Idle);
    }

    /// Batch 1214 items 14 and 15: "Record 1st person video" records what the player sees, never VRChat's camera (open or not): on a
    /// screen VRChat's window (the game alone, our panels kept out) or its part of the screen (with N4N0's menus, our panels in and the
    /// window kept out); in a headset VRChat's window (its eye, no overlay) or SteamVR's eye (overlays in). It shows on the desktop's
    /// badge there, by the headset's capsule here; a second press stops it.
    #[test]
    fn first_person_video_records_what_is_seen_and_a_second_press_stops_it() {
        assert_eq!(plan_view(false, false), ViewPlan::GameWindow);
        assert_eq!(plan_view(false, true), ViewPlan::Screen);
        assert_eq!(plan_view(true, false), ViewPlan::GameWindow);
        assert_eq!(plan_view(true, true), ViewPlan::HeadsetEye);
        let dir = std::env::temp_dir().join(format!("orbiters-fpv-{}-{}", std::process::id(), orbiters_core::clock::now_ns()));
        for (menus, vr) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut settings = orbiters_core::settings::Settings::default();
            settings.video.dir = dir.clone();
            settings.video.first_person_menus = menus;
            let ctl = Controller::new(settings);
            ctl.update(|s| {
                s.vrchat.pid = Some(std::process::id());
                s.camera_open_said = Some(true);
            });
            ctl.start_view_video(vr);
            let v = ctl.view().video_rec.clone();
            assert_eq!(v.state, VideoRecState::Starting, "menus={menus} vr={vr}");
            assert!(v.first_person && v.with_menus == menus && v.from_vr == vr, "menus={menus} vr={vr}: {v:?}");
            assert_eq!(v.desktop_badge, !vr, "menus={menus} vr={vr}: the desktop's badge says it on a screen");
            assert_eq!(v.window_mode, !vr && !menus, "menus={menus} vr={vr}: our desktop panels keep out only of the game alone");
            assert_eq!(crate::app::keeps_out_of_screen_videos(&v), menus && !vr, "menus={menus} vr={vr}: the window keeps out of a screen video");
            assert_eq!(crate::overlay::floating::recording_shown(&v).is_some(), vr, "menus={menus} vr={vr}: the headset's capsule says it in VR");
            assert!(ctl.camera_stream_owners.locked().iter().all(|o| !o), "menus={menus} vr={vr}: VRChat's camera is not touched");
            ctl.start_view_video(vr);
            assert_eq!(ctl.view().video_rec.session, v.session, "menus={menus} vr={vr}: a second Record changes nothing");
            assert_eq!(ctl.view().video_rec.state, VideoRecState::Starting);
            ctl.stop_video_session(v.session);
            assert!(matches!(ctl.view().video_rec.state, VideoRecState::Stopping | VideoRecState::Idle), "menus={menus} vr={vr}: its Stop stops it");
            ctl.stop_video_recording_now();
            assert_eq!(ctl.view().video_rec.state, VideoRecState::Idle);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// REC-05: the headset's capsule and the desktop's badge both show Stop. One stops the video; the other, pressed before it
    /// heard, used to send the same toggle and start a fresh recording. A Stop names its video now, and a Stop for a video
    /// that ended does nothing.
    #[test]
    fn a_stale_stop_never_starts_a_recording() {
        let dir = std::env::temp_dir().join(format!("orbiters-fpv-stale-{}-{}", std::process::id(), orbiters_core::clock::now_ns()));
        let mut settings = orbiters_core::settings::Settings::default();
        settings.video.dir = dir.clone();
        let ctl = Controller::new(settings);
        ctl.update(|s| {
            s.vrchat.pid = Some(std::process::id());
            s.camera_open_said = Some(true);
        });
        ctl.start_view_video(true);
        let first = ctl.view().video_rec.session;
        assert_ne!(first, 0);
        ctl.stop_video_session(first.wrapping_add(1));
        assert_eq!(ctl.view().video_rec.state, VideoRecState::Starting, "a Stop for another video stops nothing");
        ctl.stop_video_session(first);
        let dl = Instant::now() + Duration::from_secs(5);
        while (ctl.view().video_rec.state != VideoRecState::Idle || ctl.video_rec.locked().control.is_some()) && Instant::now() < dl {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(ctl.view().video_rec.state, VideoRecState::Idle);
        // The other surface's Stop, pressed late: nothing starts.
        ctl.stop_video_session(first);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(ctl.view().video_rec.state, VideoRecState::Idle, "a late Stop must not start a recording");
        assert!(ctl.video_rec.locked().control.is_none());
        ctl.stop_video_recording_now();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// REC-07: in the headset only SteamVR overlays can show a recording. With N4N0 off in SteamVR nothing could, and the press
    /// waited 3 s for nothing: it is refused at once and says what to turn on. With the camera's tiles off, a video of VRChat's
    /// camera is shown by the capsule at the top of the view instead of its Video tile.
    #[test]
    fn a_headset_video_nothing_could_show_is_refused_and_one_without_tiles_uses_the_capsule() {
        let mut settings = orbiters_core::settings::Settings::default();
        settings.steamvr_overlay = false;
        let ctl = Controller::new(settings);
        ctl.update(|s| {
            s.vrchat.pid = Some(std::process::id());
            s.camera_open_said = Some(true);
            s.steamvr.running = true;
        });
        ctl.start_view_video(true);
        assert_eq!(ctl.view().video_rec.state, VideoRecState::Idle);
        ctl.start_video_recording(true, false);
        assert_eq!(ctl.view().video_rec.state, VideoRecState::Idle);
        let notices = ctl.take_notices();
        assert!(notices.iter().any(|n| matches!(n, Notice::Toast { message, .. } if message.contains("SteamVR dashboard tab"))), "{notices:?}");
        ctl.shutdown();

        // Its own folder: never the test process's shared Videos folder, which other tests' pages watch.
        let dir = std::env::temp_dir().join(format!("orbiters-rec07-{}-{}", std::process::id(), orbiters_core::clock::now_ns()));
        let (ctl, _) = osc_controller();
        ctl.update(|s| {
            s.steamvr.running = true;
            s.settings.orbit.camera_tiles = false;
            s.settings.video.dir = dir.clone();
        });
        ctl.start_video_recording(true, false);
        let v = ctl.view().video_rec.clone();
        assert_eq!(v.state, VideoRecState::Starting);
        assert!(v.capsule && v.from_vr);
        assert!(crate::overlay::floating::recording_shown(&v).is_some(), "the capsule shows it");
        ctl.stop_video_recording_now();
        ctl.shutdown();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn recorder_unwind_clears_the_window_badge_and_exclusion_request() {
        let ctl = Controller::new(own_videos());
        ctl.video_rec.locked().control = Some(Arc::default());
        ctl.update(|s| {
            s.video_rec.window_mode = true;
            s.video_rec.desktop_badge = true;
            s.video_rec.state = VideoRecState::Recording;
        });
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _session = VideoSessionGuard(ctl.clone());
            panic!("simulated recorder unwind");
        }));
        assert!(result.is_err());
        assert_eq!(ctl.view().video_rec, VideoRecStatus::default());
        assert!(ctl.video_rec.locked().control.is_none());
        ctl.shutdown();
    }

    #[test]
    fn tools_keeps_a_desktop_stop_badge_for_a_camera_source() {
        let (ctl, _) = osc_controller();
        ctl.start_video_recording(false, true);
        let snap = ctl.view();
        assert_eq!(snap.video_rec.state, VideoRecState::Starting);
        assert!(snap.video_rec.desktop_badge);
        assert!(!snap.video_rec.window_mode);
        ctl.stop_video_recording_now();
        assert!(!ctl.view().video_rec.desktop_badge);
        ctl.shutdown();
    }

    #[test]
    fn video_switches_camera_to_stream_and_restores_exact_prior_mode_on_stop() {
        let (ctl, vrchat) = osc_controller();
        let photo = vec![(CAMERA_MODE.to_string(), OscValue::Int(1)), (CAMERA_STREAMING.to_string(), OscValue::Bool(false))];
        let lease = ctl.acquire_camera_stream_status(STREAM_OWNER_VIDEO, &photo);
        assert!(lease.acquired && lease.switched);
        let sent = recv_osc(&vrchat, Duration::from_millis(650));
        assert_eq!(sent, vec![(CAMERA_MODE.into(), rosc::OscType::Int(2)), (CAMERA_STREAMING.into(), rosc::OscType::Bool(true))]);

        ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(2)])], orbiters_core::clock::now_ns());
        ctl.release_camera_stream(STREAM_OWNER_VIDEO);
        let restored = recv_osc(&vrchat, Duration::from_millis(250));
        assert_eq!(restored, vec![(CAMERA_STREAMING.into(), rosc::OscType::Bool(false)), (CAMERA_MODE.into(), rosc::OscType::Int(1))]);
        assert!(ctl.camera_stream_owners.locked().iter().all(|o| !o));
        ctl.shutdown();
    }

    #[test]
    fn video_already_streaming_changes_nothing_and_restores_nothing() {
        let (ctl, vrchat) = osc_controller();
        let streaming = vec![(CAMERA_MODE.to_string(), OscValue::Int(2)), (CAMERA_STREAMING.to_string(), OscValue::Bool(true))];
        let lease = ctl.acquire_camera_stream_status(STREAM_OWNER_VIDEO, &streaming);
        assert!(lease.acquired && !lease.switched);
        assert!(recv_osc(&vrchat, Duration::from_millis(550)).is_empty());
        ctl.release_camera_stream(STREAM_OWNER_VIDEO);
        assert!(recv_osc(&vrchat, Duration::from_millis(250)).is_empty());
        ctl.shutdown();
    }

    /// Interleaving 1: Video starts in Photo mode -> switches to Stream -> 3D picture (owner 0) starts & finishes
    /// while Video is still running -> Stream stays on -> Video stops -> exact Photo mode + Spout off restored once.
    #[test]
    fn interleaving_video_then_3d_picture_stops_first_restores_only_when_video_ends() {
        let (ctl, vrchat) = osc_controller();
        let photo = vec![(CAMERA_MODE.to_string(), OscValue::Int(1)), (CAMERA_STREAMING.to_string(), OscValue::Bool(false))];
        let v = ctl.acquire_camera_stream_status(STREAM_OWNER_VIDEO, &photo);
        assert!(v.acquired && v.switched);
        assert_eq!(recv_osc(&vrchat, Duration::from_millis(650)).len(), 2);

        ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(2)])], orbiters_core::clock::now_ns());
        // 3D picture joins while camera is now streaming.
        let streaming = vec![(CAMERA_MODE.to_string(), OscValue::Int(2)), (CAMERA_STREAMING.to_string(), OscValue::Bool(true))];
        let p = ctl.acquire_camera_stream_status(STREAM_OWNER_CAPTURE, &streaming);
        assert!(p.acquired && !p.switched);
        // 3D picture finishes while Video still runs -> must NOT restore yet!
        ctl.release_camera_stream(STREAM_OWNER_CAPTURE);
        assert!(recv_osc(&vrchat, Duration::from_millis(250)).is_empty(), "Stream must stay on while Video still runs");

        // Video finishes -> now restores original Photo mode + Streaming=false!
        ctl.release_camera_stream(STREAM_OWNER_VIDEO);
        assert_eq!(
            recv_osc(&vrchat, Duration::from_millis(250)),
            vec![(CAMERA_STREAMING.into(), rosc::OscType::Bool(false)), (CAMERA_MODE.into(), rosc::OscType::Int(1))]
        );
        ctl.shutdown();
    }

    /// Interleaving 2: 3D picture (owner 0) starts in Photo mode -> Video (owner 3) starts -> Video stops first ->
    /// Stream stays on for 3D picture -> 3D picture stops -> exact Photo mode + Spout off restored once.
    #[test]
    fn interleaving_3d_picture_then_video_stops_first_restores_only_when_3d_picture_ends() {
        let (ctl, vrchat) = osc_controller();
        let photo = vec![(CAMERA_MODE.to_string(), OscValue::Int(1)), (CAMERA_STREAMING.to_string(), OscValue::Bool(false))];
        let p = ctl.acquire_camera_stream_status(STREAM_OWNER_CAPTURE, &photo);
        assert!(p.acquired && p.switched);
        assert_eq!(recv_osc(&vrchat, Duration::from_millis(650)).len(), 2);

        let streaming = vec![(CAMERA_MODE.to_string(), OscValue::Int(2)), (CAMERA_STREAMING.to_string(), OscValue::Bool(true))];
        ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(2)])], orbiters_core::clock::now_ns());
        let v = ctl.acquire_camera_stream_status(STREAM_OWNER_VIDEO, &streaming);
        assert!(v.acquired && !v.switched);
        // Video stops first -> Stream must stay on for 3D picture.
        ctl.release_camera_stream(STREAM_OWNER_VIDEO);
        assert!(recv_osc(&vrchat, Duration::from_millis(250)).is_empty(), "Stream must stay on while 3D picture runs");

        // 3D picture stops -> now restores Photo mode + Streaming=false.
        ctl.release_camera_stream(STREAM_OWNER_CAPTURE);
        assert_eq!(
            recv_osc(&vrchat, Duration::from_millis(250)),
            vec![(CAMERA_STREAMING.into(), rosc::OscType::Bool(false)), (CAMERA_MODE.into(), rosc::OscType::Int(1))]
        );
        ctl.shutdown();
    }

    /// Interleaving 3: QR (owner 1) + Translate (owner 2) + Video (owner 3) overlap with a custom prior mode
    /// (Stream mode with Spout off, i.e. mode=2, streaming=false) -> restores exact (mode=2, streaming=false) only on last release.
    #[test]
    fn interleaving_qr_translate_and_video_restores_exact_prior_stream_settings_once() {
        let (ctl, vrchat) = osc_controller();
        let stream_off = vec![(CAMERA_MODE.to_string(), OscValue::Int(2)), (CAMERA_STREAMING.to_string(), OscValue::Bool(false))];
        let qr = ctl.acquire_camera_stream_status(STREAM_OWNER_QR, &stream_off);
        assert!(qr.acquired && qr.switched);
        assert_eq!(recv_osc(&vrchat, Duration::from_millis(650)), vec![(CAMERA_STREAMING.into(), rosc::OscType::Bool(true))]);

        let streaming = vec![(CAMERA_MODE.to_string(), OscValue::Int(2)), (CAMERA_STREAMING.to_string(), OscValue::Bool(true))];
        assert!(ctl.acquire_camera_stream_status(crate::controller::camera_translate::STREAM_OWNER, &streaming).acquired);
        assert!(ctl.acquire_camera_stream_status(STREAM_OWNER_VIDEO, &streaming).acquired);

        ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(2)])], orbiters_core::clock::now_ns());
        ctl.release_camera_stream(STREAM_OWNER_QR);
        assert!(recv_osc(&vrchat, Duration::from_millis(150)).is_empty());
        ctl.release_camera_stream(STREAM_OWNER_VIDEO);
        assert!(recv_osc(&vrchat, Duration::from_millis(150)).is_empty());
        ctl.release_camera_stream(crate::controller::camera_translate::STREAM_OWNER);
        assert_eq!(
            recv_osc(&vrchat, Duration::from_millis(250)),
            vec![(CAMERA_STREAMING.into(), rosc::OscType::Bool(false)), (CAMERA_MODE.into(), rosc::OscType::Int(2))]
        );
        ctl.shutdown();
    }

    #[test]
    fn video_uses_received_camera_settings_only_for_the_current_route() {
        let (ctl, socket) = osc_controller();
        ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(3)]), (CAMERA_STREAMING.into(), vec![OscValue::Bool(false)])], orbiters_core::clock::now_ns());
        assert!(ctl.acquire_camera_stream_status(STREAM_OWNER_VIDEO, &[]).switched);
        assert_eq!(recv_osc(&socket, Duration::from_millis(60)), vec![(CAMERA_MODE.into(), rosc::OscType::Int(2))]);
        ctl.camera_route_changed();
        ctl.release_camera_stream(STREAM_OWNER_VIDEO);
        assert!(!ctl.acquire_camera_stream_status(STREAM_OWNER_VIDEO, &[]).acquired);
        assert!(recv_osc(&socket, Duration::from_millis(500)).is_empty());
        ctl.shutdown();
    }

    #[test]
    fn manual_mode_or_reopened_camera_cancels_the_delayed_switch_and_restore() {
        for modes in [vec![3], vec![0, 2]] {
            let (ctl, socket) = osc_controller();
            let photo = vec![(CAMERA_MODE.into(), OscValue::Int(1)), (CAMERA_STREAMING.into(), OscValue::Bool(false))];
            assert!(ctl.acquire_camera_stream_status(STREAM_OWNER_VIDEO, &photo).switched);
            assert_eq!(recv_osc(&socket, Duration::from_millis(50)).len(), 1);
            ctl.on_osc(modes.into_iter().map(|m| (CAMERA_MODE.into(), vec![OscValue::Int(m)])).collect(), orbiters_core::clock::now_ns());
            assert!(recv_osc(&socket, Duration::from_millis(500)).is_empty());
            ctl.release_camera_stream(STREAM_OWNER_VIDEO);
            assert!(recv_osc(&socket, Duration::from_millis(100)).is_empty());
            ctl.shutdown();
        }
    }

    /// Video start plan unit test across all VR/desktop + camera states.
    #[test]
    fn video_start_plan_covers_camera_desktop_and_vr_cases() {
        assert_eq!(plan_video_start(true, Some(false), false, false), VideoStartPlan::NeedCameraInVr);
        assert_eq!(plan_video_start(true, Some(true), false, false), VideoStartPlan::SpoutCamera);
        assert_eq!(plan_video_start(true, Some(false), true, false), VideoStartPlan::NeedCameraInVr);
        assert_eq!(plan_video_start(false, Some(false), false, false), VideoStartPlan::DesktopWindow);
        assert_eq!(plan_video_start(false, None, false, false), VideoStartPlan::DesktopWindow);
        assert_eq!(plan_video_start(false, None, false, true), VideoStartPlan::SpoutCamera);
        assert_eq!(plan_video_start(false, Some(true), false, false), VideoStartPlan::SpoutCamera);
    }

    /// Item A1: Camera out in ANY mode (Photo=1, Stream without Spout=2, Multi-layer=3, Drone=4) switches
    /// to Stream + Spout Stream on, and restores the exact prior mode and stream setting on stop; unknown state refuses safely.
    #[test]
    fn video_switches_every_camera_mode_to_stream_and_restores_exact_prior_state() {
        for (label, initial, expected_mode_back) in [
            ("Photo (mode 1, Spout off)", vec![(CAMERA_MODE.to_string(), OscValue::Int(1)), (CAMERA_STREAMING.to_string(), OscValue::Bool(false))], 1),
            ("Stream (mode 2, Spout off)", vec![(CAMERA_MODE.to_string(), OscValue::Int(2)), (CAMERA_STREAMING.to_string(), OscValue::Bool(false))], 2),
            ("Multi-layer (mode 3, Spout off)", vec![(CAMERA_MODE.to_string(), OscValue::Int(3)), (CAMERA_STREAMING.to_string(), OscValue::Bool(false))], 3),
            ("Drone (mode 4, Spout off)", vec![(CAMERA_MODE.to_string(), OscValue::Int(4)), (CAMERA_STREAMING.to_string(), OscValue::Bool(false))], 4),
        ] {
            let (ctl, vrchat) = osc_controller();
            let lease = ctl.acquire_camera_stream_status(STREAM_OWNER_VIDEO, &initial);
            assert!(lease.acquired && lease.switched, "{label}: must acquire and switch");
            let sent = recv_osc(&vrchat, Duration::from_millis(650));
            assert!(
                sent.contains(&(CAMERA_STREAMING.into(), rosc::OscType::Bool(true))),
                "{label}: must turn Spout Stream on, got {sent:?}"
            );
            if expected_mode_back != 2 {
                assert!(
                    sent.contains(&(CAMERA_MODE.into(), rosc::OscType::Int(2))),
                    "{label}: must switch to Stream mode (2), got {sent:?}"
                );
            }
            ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(2)])], orbiters_core::clock::now_ns());
            ctl.release_camera_stream(STREAM_OWNER_VIDEO);
            let restored = recv_osc(&vrchat, Duration::from_millis(250));
            assert_eq!(
                restored,
                vec![(CAMERA_STREAMING.into(), rosc::OscType::Bool(false)), (CAMERA_MODE.into(), rosc::OscType::Int(expected_mode_back))],
                "{label}: must restore exact previous mode and Spout setting"
            );
            ctl.shutdown();
        }
        // Unknown mode/stream state refuses safely without sending blind OSC commands.
        let (ctl, vrchat) = osc_controller();
        let lease = ctl.acquire_camera_stream_status(STREAM_OWNER_VIDEO, &[]);
        assert!(!lease.acquired && !lease.switched);
        assert!(recv_osc(&vrchat, Duration::from_millis(120)).is_empty());
        ctl.shutdown();
    }

    /// Item A2 & A3: Repeated presses while a start is in progress do not start twice or spam notices;
    /// user-fixable refusals never say "Could not save video" and never use NoticeKind::Error.
    #[test]
    fn repeated_presses_start_once_and_refusals_never_report_save_errors() {
        // 1. Repeated presses while VRChat is not running -> single Info notice, never Error, never "Could not save video".
        let mut settings = orbiters_core::settings::Settings::default();
        settings.video.dir = std::env::temp_dir();
        let ctl = Controller::new(settings);
        for _ in 0..5 {
            ctl.start_video_recording(false, false);
        }
        let notices = ctl.take_notices();
        assert_eq!(notices.len(), 1, "5 rapid presses must emit only one notice: {notices:?}");
        for n in &notices {
            match n {
                Notice::Toast { kind, message } => {
                    assert_ne!(*kind, NoticeKind::Error, "user-fixable state must not be Error: {message}");
                    assert!(!message.contains("Could not save video"), "nothing was recorded: {message}");
                }
                other => panic!("unexpected notice: {other:?}"),
            }
        }

        // 2. Repeated presses in VR with camera closed -> single Info notice, never Error.
        ctl.update(|s| {
            s.vrchat.pid = Some(std::process::id());
            s.camera_open_said = Some(false);
        });
        for _ in 0..5 {
            ctl.start_video_recording(true, false);
        }
        let notices = ctl.take_notices();
        assert_eq!(notices.len(), 1, "5 rapid VR no-camera presses must emit only one notice: {notices:?}");
        assert!(matches!(&notices[0], Notice::Toast { kind: NoticeKind::Info, message } if !message.contains("Could not save video")));

        // 3. Repeated presses while a start is already in progress -> single worker & session.
        ctl.update(|s| s.camera_open_said = Some(true));
        ctl.start_video_recording(false, false);
        let session = ctl.view().video_rec.session;
        assert_eq!(ctl.view().video_rec.state, VideoRecState::Starting);
        for _ in 0..4 {
            ctl.start_video_recording(false, false);
            ctl.start_video_recording(true, false);
        }
        assert_eq!(ctl.view().video_rec.session, session, "in-progress start must not restart");
        ctl.stop_video_recording_now();
        assert_eq!(ctl.view().video_rec.state, VideoRecState::Idle);
    }

    #[test]
    fn video_meta_rename_notes_favorite_and_delete_round_trip() {
        let root = std::env::temp_dir().join(format!("orbiters-video-meta-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let vids = root.join("videos");
        let thumbs = root.join("thumbs");
        let index = root.join("index.json");
        std::fs::create_dir_all(&vids).unwrap();
        std::fs::create_dir_all(&thumbs).unwrap();

        let p1 = vids.join("2026-12-09 Cozy Cabin.mp4");
        std::fs::write(&p1, b"mp4-bytes").unwrap();
        let t1 = thumb_path_in(&thumbs, &p1);
        std::fs::write(&t1, b"png-bytes").unwrap();

        remember_video_at(
            &index,
            VideoMeta {
                path: p1.clone(),
                content_id: None,
                world_id: "wrld_abc".into(),
                world_name: "Cozy Cabin".into(),
                instance: Some("12345".into()),
                taken: 1_700_000_000,
                duration_s: 12.5,
                width: 1920,
                height: 1080,
                thumbnail: Some(t1.clone()),
                people: vec!["Alice".into(), "Bob".into()],
                notes: String::new(),
                favorite: false,
            },
        )
        .unwrap();

        // Toggle favourite & add notes.
        let updated = update_video_meta_at(&index, &thumbs, &p1, |m| {
            m.favorite = true;
            m.notes = "Great sunset clip".into();
        })
        .unwrap();
        assert!(updated.favorite);
        assert_eq!(updated.notes, "Great sunset clip");

        // Reject empty and colliding renames.
        assert!(rename_video_at(&index, &thumbs, &p1, "   ").is_err());
        let existing = vids.join("Taken Name.mp4");
        std::fs::write(&existing, b"other").unwrap();
        assert!(rename_video_at(&index, &thumbs, &p1, "Taken Name").is_err());

        // Rename succeeds, moves file + migrates thumbnail (to content_id key) + index entry, preserves notes/favorite/people.
        let p2 = rename_video_at(&index, &thumbs, &p1, "Sunset Highlight").unwrap();
        assert_eq!(p2.file_name().unwrap(), "Sunset Highlight.mp4");
        assert!(!p1.exists() && p2.is_file());
        let loaded = load_index_at(&index);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].path, p2);
        let new_thumb = loaded[0].thumbnail.clone().expect("migrated thumbnail");
        assert!(new_thumb.is_file() && !t1.exists());
        assert!(loaded[0].favorite);
        assert_eq!(loaded[0].notes, "Great sunset clip");
        assert_eq!(loaded[0].people, vec!["Alice", "Bob"]);

        // Delete moves to recycler (simulated in temp dir), removes thumbnail and index entry.
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        delete_video_with_recycler(&index, &thumbs, &p2, |p| {
            std::fs::rename(p, bin.join(p.file_name().unwrap()))?;
            Ok(())
        })
        .unwrap();
        assert!(!p2.exists() && bin.join(p2.file_name().unwrap()).is_file() && !new_thumb.exists());
        assert!(load_index_at(&index).is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn metadata_survives_folder_move_avoids_same_name_collision_and_serializes_concurrent_writes() {
        let root = std::env::temp_dir().join(format!("orbiters-video-stable-id-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir_a = root.join("videos-old");
        let dir_b = root.join("videos-new");
        let thumbs = root.join("thumbs");
        let index = root.join("index.json");
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();
        std::fs::create_dir_all(&thumbs).unwrap();

        let clip_a = dir_a.join("Highlight.mp4");
        std::fs::write(&clip_a, b"original-highlight-video-content-12345").unwrap();
        let cid_a = file_fingerprint(&clip_a).unwrap();
        let thumb_a = thumb_path_for_id(&thumbs, &cid_a);
        std::fs::write(&thumb_a, b"thumb-a").unwrap();
        remember_video_at(
            &index,
            VideoMeta {
                path: clip_a.clone(),
                content_id: Some(cid_a.clone()),
                world_id: "wrld_1".into(),
                world_name: "Sky Pier".into(),
                taken: 1_700_000_000,
                duration_s: 14.0,
                width: 1920,
                height: 1080,
                thumbnail: Some(thumb_a.clone()),
                people: vec!["Mina".into(), "Kai".into()],
                notes: "Best take".into(),
                favorite: true,
                ..Default::default()
            },
        )
        .unwrap();

        // Move Videos folder from dir_a -> dir_b and put an unrelated same-named file back in dir_a!
        let moved = dir_b.join("Highlight.mp4");
        std::fs::rename(&clip_a, &moved).unwrap();
        std::fs::write(&clip_a, b"completely-different-unrelated-clip-99999").unwrap();

        // Scanning the moved folder finds the original metadata & thumbnail by content_id.
        let scanned_new = scan_videos_at(&index, &thumbs, &dir_b);
        assert_eq!(scanned_new.len(), 1);
        assert_eq!(scanned_new[0].path, moved);
        assert_eq!(scanned_new[0].notes, "Best take");
        assert!(scanned_new[0].favorite);
        assert_eq!(scanned_new[0].world_name, "Sky Pier");
        assert_eq!(scanned_new[0].people, vec!["Mina", "Kai"]);
        assert_eq!(scanned_new[0].thumbnail.as_deref(), Some(thumb_a.as_path()));

        // Scanning the old folder with the unrelated same-named file must NOT steal Highlight's metadata!
        let scanned_old = scan_videos_at(&index, &thumbs, &dir_a);
        assert_eq!(scanned_old.len(), 1);
        assert!(scanned_old[0].notes.is_empty(), "unrelated same-named file must not inherit note");
        assert!(!scanned_old[0].favorite, "unrelated same-named file must not inherit favourite");
        assert!(scanned_old[0].people.is_empty());

        // Concurrent writers updating two different records must BOTH survive serialization!
        let clip_c = dir_b.join("Second.mp4");
        std::fs::write(&clip_c, b"second-clip-bytes-abcdef").unwrap();
        std::thread::scope(|s| {
            let idx1 = &index;
            let th1 = &thumbs;
            let m1 = &moved;
            let idx2 = &index;
            let th2 = &thumbs;
            let c2 = &clip_c;
            s.spawn(move || {
                for i in 0..10 {
                    update_video_meta_at(idx1, th1, m1, |m| m.notes = format!("note-a-{i}")).unwrap();
                }
            });
            s.spawn(move || {
                for i in 0..10 {
                    update_video_meta_at(idx2, th2, c2, |m| {
                        m.favorite = true;
                        m.notes = format!("note-b-{i}");
                    })
                    .unwrap();
                }
            });
        });
        let after = load_index_at(&index);
        assert_eq!(after.len(), 2, "both concurrent records must survive");
        assert!(after.iter().any(|m| m.notes == "note-a-9" && m.favorite));
        assert!(after.iter().any(|m| m.notes == "note-b-9" && m.favorite));

        // Unwritable index path (parent is a regular file) must return Err and NOT bump INDEX_REV;
        // once the obstacle clears, retrying recovers and persists the note.
        let blocker = root.join("unwritable-parent");
        std::fs::write(&blocker, b"blocks directory creation").unwrap();
        let bad_index = blocker.join("index.json");
        let rev_before = index_revision_at(&bad_index);
        let err = update_video_meta_at(&bad_index, &thumbs, &moved, |m| m.notes = "recovered note".into());
        assert!(err.is_err(), "failed cache write must return Err");
        assert_eq!(index_revision_at(&bad_index), rev_before, "failed cache write must not bump the index revision");
        std::fs::remove_file(&blocker).unwrap();
        update_video_meta_at(&bad_index, &thumbs, &moved, |m| m.notes = "recovered note".into()).unwrap();
        assert_eq!(meta_for_at(&bad_index, &moved).unwrap().notes, "recovered note");
        assert!(index_revision_at(&bad_index) > rev_before, "successful recovery write must bump the index revision");

        // Edited video registration inherits favourite, notes, people, and world from source.
        let edited_path = dir_b.join("Highlight (trimmed).mp4");
        std::fs::write(&edited_path, b"edited-trimmed-bytes").unwrap();
        let edit_res = orbiters_video::edit::VideoEditResult {
            path: edited_path.clone(),
            stream_copied: false,
            smart_trimmed: false,
            duration_s: 5.0,
            width: 1920,
            height: 1080,
            frames: 150,
            hardware_encoder: false,
            bitrate_bps: 8_000_000,
        };
        let edited_meta = remember_edited_video_at(&index, &thumbs, &moved, &edit_res);
        assert!(edited_meta.favorite, "edited copy must inherit favourite");
        assert_eq!(edited_meta.notes, "note-a-9", "edited copy must inherit note");
        assert_eq!(edited_meta.people, vec!["Mina", "Kai"]);
        assert_eq!(edited_meta.world_name, "Sky Pier");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rename_uses_no_replace_move_and_rejects_separators_and_reserved_names() {
        let root = std::env::temp_dir().join(format!("orbiters-video-rename-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let vids = root.join("videos");
        let thumbs = root.join("thumbs");
        let index = root.join("index.json");
        std::fs::create_dir_all(&vids).unwrap();
        std::fs::create_dir_all(&thumbs).unwrap();

        let src = vids.join("Source.mp4");
        std::fs::write(&src, b"source-bytes-123").unwrap();

        // Separators, traversal, and Windows reserved device names are rejected.
        for bad in ["../escape", "sub/name", r"sub\name", "CON", "nul", "PRN", "AUX", "COM1", "lpt9", "CON.extra", "..."] {
            assert!(rename_video_at(&index, &thumbs, &src, bad).is_err(), "must reject invalid name {bad:?}");
        }

        // Inject destination creation right before the OS move -> must fail AND keep BOTH files byte-for-byte intact!
        let race_dest = vids.join("Raced.mp4");
        let err = rename_video_with_hook(&index, &thumbs, &src, "Raced", |dest| {
            std::fs::write(dest, b"preexisting-victim-bytes-999").unwrap();
        });
        assert!(err.is_err(), "no-replace move must refuse concurrent destination collision");
        assert_eq!(std::fs::read(&src).unwrap(), b"source-bytes-123", "source bytes must remain intact");
        assert_eq!(std::fs::read(&race_dest).unwrap(), b"preexisting-victim-bytes-999", "existing destination bytes must remain intact");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn delete_video_propagates_recycle_failure_and_keeps_file_and_metadata() {
        let root = std::env::temp_dir().join(format!("orbiters-video-del-fail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let vids = root.join("videos");
        let thumbs = root.join("thumbs");
        let index = root.join("index.json");
        std::fs::create_dir_all(&vids).unwrap();
        std::fs::create_dir_all(&thumbs).unwrap();

        let p = vids.join("2026-12-09 Precious Take.mp4");
        std::fs::write(&p, b"precious-mp4-bytes").unwrap();
        let t = thumb_path_in(&thumbs, &p);
        std::fs::write(&t, b"precious-thumb").unwrap();

        remember_video_at(
            &index,
            VideoMeta {
                path: p.clone(),
                world_id: "wrld_xyz".into(),
                world_name: "Starlight".into(),
                taken: 1_700_000_123,
                duration_s: 15.0,
                width: 1920,
                height: 1080,
                thumbnail: Some(t.clone()),
                people: vec!["Mina".into()],
                notes: "Keep this take".into(),
                favorite: true,
                ..Default::default()
            },
        )
        .unwrap();

        let err = delete_video_with_recycler(&index, &thumbs, &p, |_| anyhow::bail!("Recycle Bin unavailable"))
            .expect_err("recycle failure must be propagated, never fall back to permanent deletion");
        assert!(err.to_string().contains("Recycle Bin unavailable"), "unexpected error: {err}");

        // File, thumbnail, and metadata must all survive untouched.
        assert_eq!(std::fs::read(&p).unwrap(), b"precious-mp4-bytes");
        assert_eq!(std::fs::read(&t).unwrap(), b"precious-thumb");
        let loaded = load_index_at(&index);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].notes, "Keep this take");
        assert!(loaded[0].favorite);
        assert_eq!(loaded[0].people, vec!["Mina"]);

        let _ = std::fs::remove_dir_all(&root);
    }

    /// The real recycler, not an injected one: on a folder with no Recycle Bin (the same temp folder reached through the
    /// computer's own admin share, `\\localhost\C$\...`, which the shell treats as a network folder) Windows deletes for
    /// good and says it succeeded; the video, its thumbnail and its note must stay. On the plain local path the same
    /// file goes to the Recycle Bin (taken out of the bin again at the end: it is this test's own file).
    #[cfg(windows)]
    #[test]
    fn delete_video_never_deletes_for_good_where_there_is_no_recycle_bin() {
        let root = std::env::temp_dir().join(format!("orbiters-video-del-nobin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let vids = root.join("videos");
        let thumbs = root.join("thumbs");
        let index = root.join("index.json");
        std::fs::create_dir_all(&vids).unwrap();
        std::fs::create_dir_all(&thumbs).unwrap();
        let local = vids.join(format!("Only take {}.mp4", std::process::id()));
        std::fs::write(&local, b"only-take-bytes").unwrap();

        let text = local.to_string_lossy().to_string();
        let unc = (text.len() > 3 && &text[1..3] == ":\\").then(|| PathBuf::from(format!("\\\\localhost\\{}$\\{}", &text[..1], &text[3..])));
        if let Some(unc) = unc.filter(|u| u.is_file()) {
            remember_video_at(&index, VideoMeta { path: unc.clone(), notes: "Keep this take".into(), favorite: true, ..Default::default() }).unwrap();
            let err = delete_video_with_recycler(&index, &thumbs, &unc, recycle).expect_err("a folder without a Recycle Bin must refuse, never delete for good");
            assert!(err.to_string().contains("nothing was deleted"), "{err:#}");
            assert_eq!(std::fs::read(&local).unwrap(), b"only-take-bytes", "the video must still be there");
            let kept = load_index_at(&index);
            assert_eq!(kept.len(), 1);
            assert_eq!(kept[0].notes, "Keep this take");
        } else {
            eprintln!("no admin share here: the folder-without-a-bin half was skipped");
        }

        recycle(&local).expect("a local file goes to the Recycle Bin");
        assert!(!local.exists());
        let binned: Vec<_> = trash::os_limited::list()
            .unwrap()
            .into_iter()
            .filter(|i| std::ffi::OsStr::new(&i.name) == local.file_name().unwrap())
            .collect();
        assert_eq!(binned.len(), 1, "the recycled video must be in the Recycle Bin");
        trash::os_limited::purge_all(binned).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The viewer's Delete on a copy of a real recording, `ORBITERS_LIVE_RECYCLE=<mp4>` (a throwaway copy: it is moved):
    /// the file, its thumbnail and its entry go, and the file is in the Recycle Bin (taken out again at the end).
    #[cfg(windows)]
    #[test]
    #[ignore = "moves ORBITERS_LIVE_RECYCLE=<mp4> to the Recycle Bin"]
    fn a_real_recording_copy_goes_to_the_recycle_bin() {
        let video = PathBuf::from(std::env::var_os("ORBITERS_LIVE_RECYCLE").expect("ORBITERS_LIVE_RECYCLE"));
        let size = std::fs::metadata(&video).unwrap().len();
        let root = std::env::temp_dir().join(format!("orbiters-video-live-del-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let thumbs = root.join("thumbs");
        let index = root.join("index.json");
        std::fs::create_dir_all(&thumbs).unwrap();
        remember_video_at(&index, VideoMeta { path: video.clone(), notes: "Throwaway".into(), ..Default::default() }).unwrap();
        delete_video_with_recycler(&index, &thumbs, &video, recycle).expect("Delete");
        assert!(!video.exists(), "the copy is gone from its folder");
        assert!(load_index_at(&index).is_empty(), "and from the list");
        let binned: Vec<_> = trash::os_limited::list()
            .unwrap()
            .into_iter()
            .filter(|i| std::ffi::OsStr::new(&i.name) == video.file_name().unwrap() && i.original_parent == video.parent().unwrap())
            .collect();
        eprintln!("in the Recycle Bin: {} item(s) named {:?} from {:?} ({size} bytes)", binned.len(), video.file_name().unwrap(), video.parent().unwrap());
        assert_eq!(binned.len(), 1, "the deleted copy must be in the Recycle Bin");
        trash::os_limited::purge_all(binned).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A clip copied beside itself in File Explorer ("Take - Copy.mp4") has the same content: each copy keeps its own
    /// note and favourite, and a note on one never moves or overwrites the other's. Moving the original afterwards still
    /// carries its note (content identity for a file whose recorded path is gone).
    #[test]
    fn identical_copies_keep_their_own_notes_and_a_move_still_carries_the_note() {
        let root = std::env::temp_dir().join(format!("orbiters-video-twins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let vids = root.join("videos");
        let thumbs = root.join("thumbs");
        let index = root.join("index.json");
        std::fs::create_dir_all(&vids).unwrap();
        std::fs::create_dir_all(&thumbs).unwrap();
        let a = vids.join("Take.mp4");
        let b = vids.join("Take - Copy.mp4");
        std::fs::write(&a, b"same-bytes").unwrap();
        std::fs::write(&b, b"same-bytes").unwrap();

        update_video_meta_at(&index, &thumbs, &a, |m| {
            m.notes = "original".into();
            m.favorite = true;
        })
        .unwrap();
        update_video_meta_at(&index, &thumbs, &b, |m| m.notes = "copy".into()).unwrap();

        assert_eq!(meta_for_at(&index, &a).unwrap().notes, "original");
        assert!(meta_for_at(&index, &a).unwrap().favorite);
        assert_eq!(meta_for_at(&index, &b).unwrap().notes, "copy");
        assert!(!meta_for_at(&index, &b).unwrap().favorite);
        let listed = scan_videos_at(&index, &thumbs, &vids);
        let note_of = |p: &Path| listed.iter().find(|m| m.path == p).map(|m| m.notes.clone());
        assert_eq!(note_of(&a).as_deref(), Some("original"));
        assert_eq!(note_of(&b).as_deref(), Some("copy"));

        // The original moved to another folder outside the app: its note follows it.
        let moved_dir = root.join("moved");
        std::fs::create_dir_all(&moved_dir).unwrap();
        let moved = moved_dir.join("Take.mp4");
        std::fs::rename(&a, &moved).unwrap();
        let listed = scan_videos_at(&index, &thumbs, &moved_dir);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].notes, "original");
        assert!(listed[0].favorite);
        assert_eq!(meta_for_at(&index, &b).unwrap().notes, "copy", "the copy keeps its own note");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn worker_refusal_dedup_persists_across_retries_and_early_stop_never_reports_save_error() {
        let mut settings = orbiters_core::settings::Settings::default();
        settings.video.dir = std::env::temp_dir();
        let ctl = Controller::new(settings);
        ctl.update(|s| {
            s.vrchat.pid = Some(std::process::id());
            s.camera_open_said = Some(true);
        });

        // Two failed worker starts in a row (OSC off -> same StartConditionError) inside 3 s must emit only ONE notice.
        for _ in 0..2 {
            ctl.start_video_recording(false, false);
            let session = ctl.view().video_rec.session;
            ctl.video_indicator(session, orbiters_core::clock::now_ns());
            let dl = Instant::now() + Duration::from_secs(5);
            while ctl.view().video_rec.state != VideoRecState::Idle && Instant::now() < dl {
                std::thread::sleep(Duration::from_millis(15));
            }
            assert_eq!(ctl.view().video_rec.state, VideoRecState::Idle);
        }
        let notices = ctl.take_notices();
        assert_eq!(notices.len(), 1, "two identical worker refusals within 3 s must deduplicate to 1 notice: {notices:?}");
        assert!(matches!(&notices[0], Notice::Toast { kind: NoticeKind::Info, message } if !message.contains("Could not save video")));

        // Early stop during startup must exit cleanly with ZERO error notices and release camera owners.
        ctl.start_video_recording(false, false);
        assert_eq!(ctl.view().video_rec.state, VideoRecState::Starting);
        ctl.stop_video_recording();
        let dl = Instant::now() + Duration::from_secs(3);
        while ctl.view().video_rec.state != VideoRecState::Idle && Instant::now() < dl {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(ctl.view().video_rec.state, VideoRecState::Idle);
        assert!(ctl.take_notices().is_empty(), "early user stop before first frame must emit no error notice");
        assert!(ctl.camera_stream_owners.locked().iter().all(|o| !o));
        ctl.shutdown();
    }

    /// REC-01: the index is the only store of a video's note and favourite. Past 2,000 entries a new recording or an
    /// edited copy used to sort by date and cut the oldest rows, so the oldest clip's note was gone for good while its
    /// file stayed. Nothing the user wrote, and no entry of a file still there, is ever shed now.
    #[test]
    fn notes_and_favourites_survive_an_index_past_two_thousand_videos() {
        let root = std::env::temp_dir().join(format!("orbiters-video-index-cap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let vids = root.join("videos");
        let thumbs = root.join("thumbs");
        let index = root.join("index.json");
        std::fs::create_dir_all(&vids).unwrap();
        std::fs::create_dir_all(&thumbs).unwrap();
        let mut items = Vec::new();
        for i in 0..INDEX_SOFT_CAP {
            let path = vids.join(format!("v{i:05}.mp4"));
            std::fs::write(&path, format!("clip {i}")).unwrap();
            items.push(VideoMeta { path, taken: 1_000 + i as u64, world_name: format!("World {i}"), ..Default::default() });
        }
        let oldest = items[0].path.clone();
        items[0].notes = "Keep this one".into();
        items[0].favorite = true;
        let second = items[1].path.clone();
        save_index_at(&index, &items).unwrap();

        // A new recording, then an edited copy of a clip: both insert paths.
        let new = vids.join("new.mp4");
        std::fs::write(&new, b"new clip").unwrap();
        remember_video_at(&index, VideoMeta { path: new.clone(), taken: 99_999, ..Default::default() }).unwrap();
        let edited = vids.join("new - edited.mp4");
        std::fs::write(&edited, b"edited clip").unwrap();
        let result = orbiters_video::edit::VideoEditResult {
            path: edited.clone(),
            stream_copied: true,
            smart_trimmed: false,
            duration_s: 1.0,
            width: 2,
            height: 2,
            frames: 1,
            hardware_encoder: false,
            bitrate_bps: 0,
        };
        remember_edited_video_at(&index, &thumbs, &new, &result);

        let kept = meta_for_at(&index, &oldest).expect("the oldest clip's entry is kept");
        assert_eq!(kept.notes, "Keep this one");
        assert!(kept.favorite);
        assert_eq!(meta_for_at(&index, &second).unwrap().world_name, "World 1", "an entry of a file still there is kept");
        let listed = scan_videos_at(&index, &thumbs, &vids);
        assert_eq!(listed.len(), INDEX_SOFT_CAP + 2);
        let old = listed.iter().find(|m| m.path == oldest).unwrap();
        assert_eq!(old.notes, "Keep this one", "a fresh scan still finds the note");
        assert!(old.favorite);

        // What the index may shed: entries of files that are gone and carry nothing the user wrote, oldest first.
        std::fs::remove_file(&second).unwrap();
        std::fs::remove_file(&oldest).unwrap();
        let mut all = load_index_at(&index);
        trim_index(&mut all, INDEX_SOFT_CAP);
        assert!(all.iter().all(|m| m.path != second), "a gone file with nothing written is shed");
        assert!(all.iter().any(|m| m.path == oldest && m.notes == "Keep this one"), "a noted entry whose file moved is kept");
        let _ = std::fs::remove_dir_all(&root);
    }
}
