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
    control: Option<Arc<orbiters_video::RecordingControl>>,
    worker: Option<std::thread::JoinHandle<()>>,
    shutdown: bool,
    pid: Option<u32>,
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
    let indexed: HashMap<String, VideoMeta> = load_index().into_iter().map(|m| (m.path.to_string_lossy().to_lowercase(), m)).collect();
    let mut out = Vec::new();
    for entry in read.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_mp4 = orbiters_video::is_finished_video(&path);
        if !is_mp4 {
            continue;
        }
        let key = path.to_string_lossy().to_lowercase();
        if let Some(mut meta) = indexed.get(&key).cloned() {
            meta.path = path;
            out.push(meta);
            continue;
        }
        let taken =
            entry.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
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
            if !p.is_file() || !orbiters_video::is_finished_video(&p) {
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
    pub fn start_video_recording(self: &Shared, from_vr: bool) {
        let mut active = self.video_rec.locked();
        if !orbiters_video::is_supported() || active.shutdown || active.control.is_some() {
            return;
        }
        let snap = self.view();
        let Some(pid) = snap.vrchat.pid else {
            self.notify(NoticeKind::Error, tr("Open VRChat's camera first"));
            return;
        };
        if snap.vrchat.runs.len() > 1 {
            self.notify(NoticeKind::Error, tr("Video recording needs a single running VRChat game."));
            return;
        }
        let settings = snap.settings.video.clone();
        let world = snap.vrchat.world.clone();
        let taken = orbiters_core::visited::now();
        let session = orbiters_core::clock::now_ns();
        let mic = settings.record_mic;
        let guide = settings.framing;
        let config = orbiters_video::RecordConfig {
            world_name: world.world_name.clone().unwrap_or_default(),
            settings,
            vrchat_pid: pid,
            spout_sender: snap.settings.spout_sender.clone(),
            mic_id: Some(snap.settings.performance.mic_device.clone()).filter(|id| !id.is_empty()),
        };
        let control = Arc::new(orbiters_video::RecordingControl::default());
        active.control = Some(control.clone());
        active.pid = Some(pid);
        self.update(|s| s.video_rec = VideoRecStatus { session, from_vr, mic, guide, state: VideoRecState::Starting, ..Default::default() });
        let ctl = self.clone();
        let worker = std::thread::Builder::new().name("video-record".into()).spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // Capture starts only once the originating overlay has shown Starting.
                let start = Instant::now();
                while !control.visible(orbiters_core::clock::now_ns()) {
                    if control.stopped() {
                        return Ok(());
                    }
                    anyhow::ensure!(start.elapsed() < Duration::from_secs(3), "{}", tr("Video recording did not start in time."));
                    std::thread::sleep(Duration::from_millis(20));
                }
                let result = orbiters_video::record(config, control.clone(), |path, source, seconds| {
                    ctl.update(|s| {
                        if !control.stopped() && s.video_rec.state != VideoRecState::Stopping {
                            s.video_rec.state = VideoRecState::Recording;
                            s.video_rec.seconds = seconds;
                            s.video_rec.path = Some(path.to_owned());
                            s.video_rec.source = Some(source.into());
                        }
                    });
                })?;
                ctl.update(|s| s.video_rec.state = VideoRecState::Stopping);
                let thumb = ensure_thumbnail(&result.path);
                remember_video(VideoMeta {
                    path: result.path.clone(),
                    world_id: world.world_id.clone().unwrap_or_default(),
                    world_name: world.world_name.clone().unwrap_or_default(),
                    instance: world.instance.clone(),
                    taken,
                    duration_s: result.duration_s,
                    width: result.width,
                    height: result.height,
                    thumbnail: thumb,
                });
                ctl.bump_library();
                use orbiters_video::StopReason;
                if result.audio_incomplete {
                    ctl.notify(NoticeKind::Warning, tr("Some requested audio was unavailable during this recording."));
                }
                match &result.stopped_reason {
                    StopReason::LowDisk => ctl.notify(NoticeKind::Warning, tr("Disk space is running low: video recording stopped and saved.")),
                    StopReason::Error(e) => ctl.notify(NoticeKind::Warning, tr!("Video recording ended early: {error}", error = e)),
                    _ => {}
                }
                ctl.push_notice(Notice::VideoSaved {
                    path: result.path,
                    duration_s: result.duration_s.round() as u64,
                    interrupted: !matches!(result.stopped_reason, StopReason::User),
                });
                Ok::<_, anyhow::Error>(())
            }))
            .unwrap_or_else(|_| Err(anyhow::anyhow!("{}", tr("Video recording stopped unexpectedly."))));
            if let Err(e) = result {
                ctl.notify(NoticeKind::Error, tr!("Could not save video: {error}", error = format!("{e:#}")));
            }
            let mut active = ctl.video_rec.locked();
            active.control = None;
            ctl.update(|s| s.video_rec = VideoRecStatus::default());
        });
        match worker {
            Ok(worker) => active.worker = Some(worker),
            Err(e) => {
                active.control = None;
                self.update(|s| s.video_rec = VideoRecStatus::default());
                self.notify(NoticeKind::Error, e.to_string());
            }
        }
    }

    pub fn video_indicator(&self, session: u64, shown_ns: u64) {
        let active = self.video_rec.locked();
        if let Some(control) = &active.control {
            let snap = self.view();
            if snap.video_rec.session == session {
                if shown_ns == 0 || snap.vrchat.pid != active.pid || snap.vrchat.runs.len() > 1 {
                    control.stop();
                    self.update(|s| s.video_rec.state = VideoRecState::Stopping);
                } else {
                    control.shown(shown_ns.min(orbiters_core::clock::now_ns()));
                }
            }
        }
    }

    pub fn stop_video_recording(&self) {
        if let Some(control) = &self.video_rec.locked().control {
            control.stop();
            self.update(|s| s.video_rec.state = VideoRecState::Stopping);
        }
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

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn ipc_overlay_stop_and_shutdown_during_start_leave_no_worker_or_camera_loan() {
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        ctl.update(|s| s.vrchat.pid = Some(std::process::id()));
        ctl.start_video_recording(true);
        assert_eq!(ctl.view().video_rec.state, VideoRecState::Starting);
        let id = ctl.view().video_rec.session;
        ctl.start_video_recording(false);
        assert_eq!(ctl.view().video_rec.session, id);
        ctl.video_indicator(id.wrapping_add(1), orbiters_core::clock::now_ns());
        assert!(!ctl.video_rec.locked().control.as_ref().unwrap().visible(orbiters_core::clock::now_ns()));
        ctl.stop_video_recording();
        ctl.stop_video_recording_now();
        assert_eq!(ctl.view().video_rec.state, VideoRecState::Idle);
        assert!(ctl.video_rec.locked().worker.is_none());
        assert!(ctl.camera_stream_owners.locked().iter().all(|owner| !owner));
        ctl.start_video_recording(false);
        assert_eq!(ctl.view().video_rec.state, VideoRecState::Idle);
    }
}
