//! Quick video recording controller (`orbiters-video`) and cached metadata/thumbnails for Photos & captures.

use super::{Controller, Notice, NoticeKind, Shared, STREAM_OWNER_VIDEO};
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

/// Clear the indicator and overlay capture affinity even if finalization or error reporting unwinds.
struct VideoSessionGuard(Shared);

impl Drop for VideoSessionGuard {
    fn drop(&mut self) {
        let mut active = self.0.video_rec.locked();
        active.control = None;
        active.pid = None;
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

pub(super) fn has_live_spout_camera(preferred: &str) -> bool {
    #[cfg(windows)]
    {
        let senders = orbiters_spout::list_senders();
        orbiters_core::video::camera_sender(senders.iter().map(String::as_str), preferred).is_some()
    }
    #[cfg(not(windows))]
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

impl Controller {
    pub fn start_video_recording(self: &Shared, from_vr: bool, from_tools: bool) {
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
        let now = orbiters_core::clock::now_ns();
        let desktop_panel_recent = snap.orbit.camera_panel_seen_ns.is_some_and(|seen| now.saturating_sub(seen) < 2_000_000_000);
        let spout_live = has_live_spout_camera(&snap.settings.spout_sender);
        let plan = plan_video_start(from_vr, snap.camera_open_said, spout_live, desktop_panel_recent);
        let (target, window_mode) = match plan {
            VideoStartPlan::NeedCameraInVr => {
                self.notify(NoticeKind::Info, tr("Open VRChat's camera first to record a video."));
                return;
            }
            VideoStartPlan::SpoutCamera => (orbiters_video::VideoTarget::SpoutCamera, false),
            VideoStartPlan::DesktopWindow => (orbiters_video::VideoTarget::DesktopWindow { hwnd: None }, true),
        };
        let settings = snap.settings.video.clone();
        let world = snap.vrchat.world.clone();
        let taken = orbiters_core::visited::now();
        let session = now;
        let mic = settings.record_mic;
        let guide = settings.framing;
        let preferred_spout = snap.settings.spout_sender.clone();
        let config = orbiters_video::RecordConfig {
            world_name: world.world_name.clone().unwrap_or_default(),
            settings,
            vrchat_pid: pid,
            spout_sender: preferred_spout.clone(),
            mic_id: Some(snap.settings.performance.mic_device.clone()).filter(|id| !id.is_empty()),
            target,
        };
        let control = Arc::new(orbiters_video::RecordingControl::default());
        active.control = Some(control.clone());
        active.pid = Some(pid);
        self.update(|s| {
            s.video_rec = VideoRecStatus {
                session,
                from_vr,
                mic,
                guide,
                window_mode,
                desktop_badge: window_mode || (!from_vr && from_tools),
                state: VideoRecState::Starting,
                ..Default::default()
            }
        });
        let ctl = self.clone();
        let worker = std::thread::Builder::new().name("video-record".into()).spawn(move || {
            let _session = VideoSessionGuard(ctl.clone());
            let mut stream_guard = CameraStreamGuard { ctl: ctl.clone(), active: false };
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

                // Point 1: Camera out but not streaming -> switch VRChat's camera to Stream over OSC via the
                // single shared camera stream owner, and restore its exact previous settings on every exit path.
                if target == orbiters_video::VideoTarget::SpoutCamera {
                    let lease = ctl.acquire_video_stream(pid, &control, &preferred_spout);
                    if lease.acquired {
                        stream_guard.active = true;
                        if lease.switched {
                            ctl.update(|s| {
                                if s.video_rec.session == session {
                                    s.video_rec.switched_stream = true;
                                }
                            });
                            ctl.notify(NoticeKind::Info, tr("Switched VRChat's camera to Stream for this recording."));
                        }
                        if !has_live_spout_camera(&preferred_spout) {
                            // Wait briefly for VRChat's Spout sender to appear after Mode=2 & Streaming=true (400 ms delay).
                            let wait_until = Instant::now() + Duration::from_millis(2_500);
                            while Instant::now() < wait_until && !has_live_spout_camera(&preferred_spout) {
                                if control.stopped() || !control.visible(orbiters_core::clock::now_ns()) {
                                    return Ok(());
                                }
                                std::thread::sleep(Duration::from_millis(40));
                            }
                        }
                    } else if ctl.view().camera_open_said == Some(false) {
                        anyhow::bail!("{}", tr("Open VRChat's camera first to record a video."));
                    } else {
                        anyhow::bail!("{}", tr("In VRChat's camera, choose Stream mode and enable Spout Stream, then press Video again."));
                    }
                }

                anyhow::ensure!(control.visible(orbiters_core::clock::now_ns()) && ctl.view().vrchat.pid == Some(pid)
                    && ctl.view().vrchat.runs.len() <= 1, "{}", tr("Video recording already stopped."));
                let audio_ctl = ctl.clone();
                let result = orbiters_video::record(config, control.clone(), |p| {
                    ctl.update(|s| {
                        if !control.stopped() && s.video_rec.state != VideoRecState::Stopping {
                            s.video_rec.state = VideoRecState::Recording;
                            s.video_rec.seconds = p.seconds;
                            s.video_rec.path = Some(p.path.to_owned());
                            s.video_rec.source = Some(p.source.into());
                            s.video_rec.audio_system_fallback = p.audio_system_fallback;
                        }
                    });
                }, move || {
                    audio_ctl.notify(NoticeKind::Warning, tr("Per-app audio isn't available on this Windows version: other apps' sound will be in the video."));
                })?;
                // Restore VRChat's camera immediately after capture ends (before thumbnail extraction).
                if stream_guard.active {
                    stream_guard.active = false;
                    ctl.release_camera_stream(STREAM_OWNER_VIDEO);
                }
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
            drop(stream_guard);
            if let Err(e) = result {
                ctl.notify(NoticeKind::Error, tr!("Could not save video: {error}", error = format!("{e:#}")));
            }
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
    use crate::controller::{CAMERA_MODE, CAMERA_STREAMING, STREAM_OWNER_CAPTURE, STREAM_OWNER_QR};
    use orbiters_core::osc::OscValue;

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

    fn osc_controller() -> (Shared, std::net::UdpSocket) {
        let vrchat = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        vrchat.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let mut settings = orbiters_core::settings::Settings::default();
        settings.osc.vrchat_port = vrchat.local_addr().unwrap().port();
        let ctl = Controller::new(settings);
        ctl.start_osc_with(false);
        ctl.update(|s| {
            s.vrchat.pid = Some(std::process::id());
            s.camera_open_said = Some(true);
        });
        (ctl, vrchat)
    }

    #[test]
    fn ipc_overlay_stop_and_shutdown_during_start_leave_no_worker_or_camera_loan() {
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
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

    #[test]
    fn desktop_without_camera_selects_window_mode_and_touches_no_camera_owner() {
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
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

    #[test]
    fn recorder_unwind_clears_the_window_badge_and_exclusion_request() {
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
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
}
