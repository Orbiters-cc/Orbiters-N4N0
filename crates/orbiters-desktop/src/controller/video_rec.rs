//! Quick video recording controller (`orbiters-video`) and cached metadata/thumbnails for Photos & captures.

use super::{Controller, Notice, NoticeKind, Shared};
use crate::state::{VideoRecState, VideoRecStatus};
use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Slot in `Controller::camera_stream_owners` for quick video recording.
pub const STREAM_OWNER: usize = 3;

/// Cached metadata for a recorded `.mp4` video (kept in `cache_dir()/videos/index.json` so the user's Videos folder
/// holds only clean `.mp4` files).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct VideoMeta {
    pub path: PathBuf,
    pub world_id: String,
    pub world_name: String,
    pub instance: Option<String>,
    pub taken: u64,
    pub duration_s: f64,
    pub width: u32,
    pub height: u32,
    pub thumbnail: Option<PathBuf>,
}

/// Active recording handle held by [`Controller`].
#[derive(Default)]
pub(super) struct ActiveVideo {
    recorder: Option<orbiters_video::Recorder>,
    context: Option<RecordingContext>,
    generation: u64,
}

#[derive(Clone, Debug)]
struct RecordingContext {
    world_id: String,
    world_name: String,
    instance: Option<String>,
    taken: u64,
    output_path: PathBuf,
}

fn cache_root() -> PathBuf {
    orbiters_core::paths::cache_dir().join("videos")
}

fn index_file() -> PathBuf {
    cache_root().join("index.json")
}

fn thumb_path_for(video_path: &Path) -> PathBuf {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(video_path.to_string_lossy().to_lowercase().as_bytes());
    let hex = format!("{:x}", h.finalize());
    cache_root().join("thumbs").join(format!("{}.png", &hex[..20]))
}

/// Loads the cached video index from `cache_dir()/videos/index.json`.
pub fn load_index() -> Vec<VideoMeta> {
    let Ok(Some(text)) = orbiters_core::read_text(&index_file()) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<VideoMeta>>(&text).unwrap_or_default()
}

fn save_index(items: &[VideoMeta]) {
    let path = index_file();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(bytes) = serde_json::to_vec(items) {
        orbiters_core::write_atomic(&path, &bytes).or_log("video index could not be saved");
    }
}

/// Ensures a thumbnail PNG exists in cache for `video_path`, extracting the first frame if needed.
pub fn ensure_thumbnail(video_path: &Path) -> Option<PathBuf> {
    let thumb = thumb_path_for(video_path);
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

/// Records a finished video in the metadata cache and extracts its thumbnail.
pub fn remember_video(meta: VideoMeta) {
    let mut items = load_index();
    let key = meta.path.to_string_lossy().to_lowercase();
    items.retain(|m| m.path.to_string_lossy().to_lowercase() != key);
    items.push(meta);
    if items.len() > 2000 {
        items.sort_by_key(|m| std::cmp::Reverse(m.taken));
        items.truncate(2000);
    }
    save_index(&items);
}

/// Lists all `.mp4` videos in `dir`, merged with cached metadata (world, duration, dimensions, thumbnail).
pub fn scan_videos(dir: &Path) -> Vec<VideoMeta> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let indexed: HashMap<String, VideoMeta> = load_index()
        .into_iter()
        .map(|m| (m.path.to_string_lossy().to_lowercase(), m))
        .collect();
    let mut out = Vec::new();
    for entry in read.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_mp4 = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4"));
        if !is_mp4 {
            continue;
        }
        let key = path.to_string_lossy().to_lowercase();
        if let Some(mut meta) = indexed.get(&key).cloned() {
            meta.path = path;
            out.push(meta);
            continue;
        }
        let taken = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let thumb = thumb_path_for(&path);
        out.push(VideoMeta {
            path,
            world_id: String::new(),
            world_name: String::new(),
            instance: None,
            taken,
            duration_s: 0.0,
            width: 0,
            height: 0,
            thumbnail: thumb.is_file().then_some(thumb),
        });
    }
    out.sort_by_key(|m| std::cmp::Reverse(m.taken));
    out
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
            if !p.is_file() || !p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("mp4")) {
                return None;
            }
            let m = e.metadata().ok()?;
            Some((p, m.modified().ok(), m.len()))
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files.hash(&mut hasher);
    hasher.finish()
}

impl Controller {
    /// Starts a quick `.mp4` video recording from VRChat's Stream Camera (or VRChat's window on desktop).
    pub fn start_video_recording(self: &Shared, from_vr: bool) {
        if !orbiters_video::is_supported() {
            self.notify(NoticeKind::Error, tr("Quick video recording is only available on Windows for now."));
            return;
        }
        let snap = self.view();
        if snap.video_rec.state != VideoRecState::Idle {
            return;
        }
        let settings = snap.settings.video.clone();
        let dir = settings.dir.clone();
        if let Err(e) = orbiters_video::check_disk_space(&dir) {
            self.notify(NoticeKind::Error, e.to_string());
            return;
        }
        let world = snap.vrchat.world.clone();
        let world_name = world.world_name.clone().unwrap_or_default();
        let world_id = world.world_id.clone().unwrap_or_default();
        let instance = world.instance.clone();
        let vrchat_pid = snap.vrchat.pid;
        let spout_sender = snap.settings.spout_sender.clone();
        let mic_id = (!snap.settings.performance.mic_device.is_empty()).then(|| snap.settings.performance.mic_device.clone());
        let camera_open = snap.camera_open_said == Some(true);

        let generation = {
            let mut active = self.video_rec.locked();
            if active.recorder.is_some() {
                return;
            }
            active.generation = active.generation.wrapping_add(1);
            active.generation
        };
        self.update(|s| {
            s.video_rec = VideoRecStatus {
                state: VideoRecState::Starting,
                seconds: 0,
                path: None,
                source: None,
                error: None,
            };
        });

        let ctl = Arc::clone(self);
        let _ = std::thread::Builder::new().name("video-start".into()).spawn(move || { // i18n: not shown (thread name)
            // If VRChat's camera is open, acquire its Stream Camera over OSC so Spout starts automatically.
            let mut acquired_stream = false;
            if camera_open {
                let values = ctl.camera_values();
                if ctl.acquire_camera_stream(STREAM_OWNER, &values) {
                    acquired_stream = true;
                    #[cfg(windows)]
                    {
                        let wait_until = Instant::now() + Duration::from_millis(700);
                        while Instant::now() < wait_until && orbiters_video::capture::find_vrchat_spout_sender(&spout_sender).is_none() {
                            std::thread::sleep(Duration::from_millis(40));
                        }
                    }
                }
            }
            let _ = std::fs::create_dir_all(&dir);
            let output_path = orbiters_video::next_video_path(&dir, &world_name);
            let config = orbiters_video::RecordConfig {
                output_path: output_path.clone(),
                settings,
                vrchat_pid,
                spout_sender,
                mic_id,
                allow_window_fallback: !from_vr,
            };
            match orbiters_video::Recorder::start(config) {
                Ok(recorder) => {
                    let src_label = match recorder.source() {
                        Some(orbiters_video::RecordSource::Spout(name)) => Some(name),
                        Some(orbiters_video::RecordSource::Window) => Some("VRChat".into()),
                        None => None,
                    };
                    let ctx = RecordingContext {
                        world_id,
                        world_name,
                        instance,
                        taken: orbiters_core::visited::now(),
                        output_path: output_path.clone(),
                    };
                    let still_current = {
                        let mut active = ctl.video_rec.locked();
                        if active.generation == generation && ctl.view().video_rec.state == VideoRecState::Starting {
                            active.recorder = Some(recorder);
                            active.context = Some(ctx);
                            true
                        } else {
                            // Stop was asked while starting: finalize right away.
                            let _ = recorder.stop();
                            false
                        }
                    };
                    if !still_current {
                        if acquired_stream {
                            ctl.release_camera_stream(STREAM_OWNER);
                        }
                        ctl.update(|s| s.video_rec = VideoRecStatus::default());
                        return;
                    }
                    ctl.update(|s| {
                        s.video_rec = VideoRecStatus {
                            state: VideoRecState::Recording,
                            seconds: 0,
                            path: Some(output_path),
                            source: src_label,
                            error: None,
                        };
                    });
                    spawn_monitor(ctl, generation);
                }
                Err(e) => {
                    if acquired_stream {
                        ctl.release_camera_stream(STREAM_OWNER);
                    }
                    let msg = format!("{e:#}");
                    ctl.update(|s| {
                        s.video_rec = VideoRecStatus {
                            state: VideoRecState::Idle,
                            seconds: 0,
                            path: None,
                            source: None,
                            error: Some(msg.clone()),
                        };
                    });
                    ctl.notify(NoticeKind::Error, msg);
                }
            }
        });
    }

    /// Stops and finalizes the active quick video recording (non-blocking for the caller).
    pub fn stop_video_recording(self: &Shared) {
        let taken = {
            let mut active = self.video_rec.locked();
            let rec = active.recorder.take();
            let ctx = active.context.take();
            if rec.is_none() {
                // Cancel a recording still in Starting state.
                if self.view().video_rec.state == VideoRecState::Starting {
                    active.generation = active.generation.wrapping_add(1);
                }
                return;
            }
            (rec, ctx)
        };
        let (Some(recorder), ctx) = taken else { return };
        self.update(|s| s.video_rec.state = VideoRecState::Stopping);
        let ctl = Arc::clone(self);
        let _ = std::thread::Builder::new().name("video-stop".into()).spawn(move || { // i18n: not shown (thread name)
            ctl.finish_video(recorder, ctx);
        });
    }

    /// Synchronously stops and finalizes any active video recording (called during app shutdown so the `.mp4` is
    /// always finalized before the process exits).
    pub(super) fn stop_video_recording_now(&self) {
        let taken = {
            let mut active = self.video_rec.locked();
            active.generation = active.generation.wrapping_add(1);
            (active.recorder.take(), active.context.take())
        };
        if let (Some(recorder), ctx) = taken {
            self.finish_video(recorder, ctx);
        }
    }

    fn finish_video(&self, recorder: orbiters_video::Recorder, ctx: Option<RecordingContext>) {
        let result = recorder.stop();
        self.release_camera_stream(STREAM_OWNER);
        self.update(|s| s.video_rec = VideoRecStatus::default());
        match result {
            Ok(res) => {
                let thumb = ensure_thumbnail(&res.path);
                let meta = VideoMeta {
                    path: res.path.clone(),
                    world_id: ctx.as_ref().map(|c| c.world_id.clone()).unwrap_or_default(),
                    world_name: ctx.as_ref().map(|c| c.world_name.clone()).unwrap_or_default(),
                    instance: ctx.as_ref().and_then(|c| c.instance.clone()),
                    taken: ctx.as_ref().map(|c| c.taken).unwrap_or_else(orbiters_core::visited::now),
                    duration_s: res.duration_s,
                    width: res.width,
                    height: res.height,
                    thumbnail: thumb,
                };
                remember_video(meta);
                self.bump_library();
                let interrupted = !matches!(res.stopped_reason, orbiters_video::StopReason::User);
                if let orbiters_video::StopReason::LowDisk = res.stopped_reason {
                    self.notify(NoticeKind::Warning, tr("Disk space is running low: video recording stopped and saved."));
                } else if let orbiters_video::StopReason::Error(err) = &res.stopped_reason {
                    self.notify(NoticeKind::Warning, tr!("Video recording ended early: {error}", error = err));
                }
                self.push_notice(Notice::VideoSaved {
                    path: res.path,
                    duration_s: res.duration_s.round() as u64,
                    interrupted,
                });
            }
            Err(e) => {
                if let Some(ctx) = ctx.filter(|c| c.output_path.is_file()) {
                    self.bump_library();
                    self.push_notice(Notice::VideoSaved { path: ctx.output_path, duration_s: 0, interrupted: true });
                }
                self.notify(NoticeKind::Error, tr!("Could not save video: {error}", error = format!("{e:#}")));
            }
        }
    }
}

/// Polls the live recorder twice a second to keep `Snapshot::video_rec.seconds` updated and finalize promptly if the
/// recording stops on its own (VRChat closed, low disk, error).
fn spawn_monitor(ctl: Shared, generation: u64) {
    let _ = std::thread::Builder::new().name("video-watch".into()).spawn(move || { // i18n: not shown (thread name)
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let (elapsed, finished) = {
                let active = ctl.video_rec.locked();
                if active.generation != generation {
                    return;
                }
                let Some(rec) = active.recorder.as_ref() else {
                    return;
                };
                (rec.elapsed_s(), rec.finished())
            };
            if finished {
                let taken = {
                    let mut active = ctl.video_rec.locked();
                    if active.generation != generation {
                        return;
                    }
                    (active.recorder.take(), active.context.take())
                };
                if let (Some(recorder), ctx) = taken {
                    ctl.finish_video(recorder, ctx);
                }
                return;
            }
            if ctl.view().video_rec.seconds != elapsed {
                ctl.update(|s| {
                    if s.video_rec.state == VideoRecState::Recording {
                        s.video_rec.seconds = elapsed;
                    }
                });
            }
        }
    });
}
