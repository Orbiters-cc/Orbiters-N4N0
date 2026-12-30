//! In-app video viewer and editor for "Photos & captures".
//!
//! Opens recorded `.mp4` videos in Orbiters' own lightbox instead of handing off to the system player:
//! - Off-thread playback (`orbiters_video::player::VideoPlayer`: Media Foundation on Windows, AVFoundation on a Mac;
//!   [`orbiters_video::can_play`], not recording) with audio routed through Orbiters' own `orbiters_sound::PcmStream`
//!   (default-device-following output, zero GPL codecs).
//! - Play/pause (`Space`), single timeline scrubber with integrated trim handles, frame stepping (`,` / `.`),
//!   ±5 s seek (`←`/`→`), volume/mute (`M`), loop (`L`), and fullscreen (`F` / `Esc`) — all suppressed while typing.
//! - The window grows out of the video's card and goes back into it ([`Morph`], as every other medium's), sized to the video's own shape: nothing
//!   black around it, but the light of its own frame ([`backlight`]). Full screen is the window's own ([`full_screen`]).
//! - Metadata & management: full wrapping title, inline rename, favourite star, world/date/instance people, notes,
//!   copy file, show in folder, open in system player, and delete (to Recycle Bin, with fresh-press confirmation).
//! - Inline Trim & Crop editor: a timeline of the video's frames with a grip at each end ([`timeline`]) and exact times,
//!   "Set start" / "Set end" buttons at the playhead, Social media & Broadcast and film framing guides, cancellable
//!   background export that inherits metadata even if the viewer closes, and off-thread "Save frame" PNG export.

mod backlight;
mod full_screen;
mod timeline;

use super::sharing::Source;
use super::{Cx, Job};
use crate::controller::shares::{Entry, Local};
use crate::controller::video_rec;
use backlight::Backlight;
use egui::{pos2, vec2, Align2, Color32, ColorImage, CursorIcon, Id, Key, Order, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, UiBuilder};
use orbiters_core::video::{FramingGuide, VideoQuality};
use orbiters_i18n::{mark, tr};
use full_screen::FullScreen;
use orbiters_ui::{
    anim::{self, Spring},
    feedback, icons, morph, paint,
    theme::{self, weight, Txt},
    viewer::{self, Morph},
    widgets::{self, Button, Chip, IconButton, Size, Variant},
};
use orbiters_video::edit::{compute_edit_crop, export_edited_video, is_edit_cancelled, VideoEditOptions, VideoEditResult};
use orbiters_video::player::{AudioSink, DecodedFrame, LetGo, PlayerState, VideoPlayer};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    Arc,
};
use std::time::Duration;
use timeline::{Act, Timeline, Times};

/// Every opening gets springs of its own.
static OPENED: AtomicU64 = AtomicU64::new(0);

/// Bridges `orbiters_video::player::AudioSink` onto Orbiters' own `orbiters_sound::PcmStream` output path.
pub(crate) struct SoundAudioSink(pub(crate) orbiters_sound::PcmStream);

impl AudioSink for SoundAudioSink {
    fn push(&self, stereo_48khz_f32: &[f32]) {
        self.0.push(stereo_48khz_f32);
    }
    fn clear(&self) {
        self.0.clear();
    }
    fn buffered_frames(&self) -> usize {
        self.0.buffered_frames()
    }
    fn set_volume(&self, volume: f32) {
        self.0.set_volume(volume);
    }
    fn set_muted(&self, muted: bool) {
        self.0.set_muted(muted);
    }
    fn set_paused(&self, paused: bool) {
        self.0.set_paused(paused);
    }
    fn played_frames(&self) -> u64 {
        self.0.played_frames()
    }
    fn tracks_played_frames(&self) -> bool {
        true
    }
    fn device_generation(&self) -> u64 {
        self.0.device_generation()
    }
}

/// Actions emitted by [`VideoViewer::show`] back to `gallery.rs`.
#[derive(Default)]
pub struct ViewerOutcome {
    pub closed: bool,
    pub step: Option<i32>,
    pub copy_file: Option<PathBuf>,
    pub changed: bool,
    pub open_edited: Option<PathBuf>,
}

/// Lightbox video player + details + Trim & Crop editor for a local `.mp4` entry.
pub struct VideoViewer {
    pub entry: Entry,
    pub path: PathBuf,
    pub neighbours: (bool, bool),
    player: Option<VideoPlayer>,
    player_error: Option<String>,
    texture: Option<TextureHandle>,
    last_serial: u64,
    last_frame: Option<Arc<DecodedFrame>>,
    /// Cached UI snapshot (also populated by [`VideoViewer::staged`] for screenshots).
    state: PlayerState,
    volume: f32,
    muted: bool,
    looping: bool,
    /// The window is full screen for the video, while it is.
    full: Option<FullScreen>,
    /// The card it came out of, when its page draws it under the window (set every frame; none when it scrolled away).
    pub source: Option<Source>,
    /// Where it opens from (its card's picture) and that rect's corner radius; the middle of the page when not given.
    origin: Option<(Rect, f32)>,
    morph: Option<Morph>,
    /// Its card is gone (scrolled away, the video deleted): it closes where it is, fading.
    lost: bool,
    deleted: bool,
    /// Landed back on its card on the last frame drawn.
    finished: bool,
    /// Where its window was drawn last.
    window: Rect,
    /// The card's picture, shown until the video's first frame is there; and what the window showed before this video.
    pub poster: Option<TextureHandle>,
    before: Option<TextureHandle>,
    light: Backlight,
    timeline: Timeline,
    /// Metadata & inline editing fields.
    name_draft: String,
    renaming: bool,
    notes_draft: String,
    notes_saved: String,
    /// The note draft whose save failed while the viewer was being left: the viewer stayed open and said so. Leaving
    /// again with this same draft discards it, as the message said.
    notes_discard_armed: Option<String>,
    favorite: bool,
    people: Vec<(Option<String>, String)>,
    people_job: Job<Vec<(Option<String>, String)>>,
    /// Off-thread PNG save job for the displayed frame.
    save_frame_job: Job<Result<(), String>>,
    /// A new name or the bin, off-thread: it waits until the player let go of the file first.
    file_job: Job<FileDone>,
    /// The person left while that went on: the viewer closes once it is done.
    leave_after_file: bool,
    /// Delete two-step confirmation.
    confirm_delete: bool,
    /// Trim & crop panel state.
    edit_open: bool,
    trim_start_s: f64,
    trim_end_s: f64,
    /// The seek the start handle asked for, until the frame shown for it arrives: the start is then that frame's own time,
    /// the frame the person sees, which is the first frame a saved copy keeps (REC-09).
    start_seek: Option<u64>,
    /// What was kept slid as one with that seek: this long, whatever frame it starts on.
    start_keeps: Option<f64>,
    guide: FramingGuide,
    export_job: Job<Result<VideoEditResult, String>>,
    export_progress: Arc<AtomicU32>,
    export_cancel: Option<Arc<AtomicBool>>,
    last_saved_copy: Option<PathBuf>,
    /// Inline status/feedback banner inside the viewer.
    status_note: Option<(bool, String)>,
    fixture: bool,
    /// A save just ended: its note (and Open copy) is scrolled into view once, below the editor it would otherwise be under.
    reveal_note: bool,
    /// Plays without sound (the screenshot harness and tests on a computer someone uses): the real player, no output device.
    silent: bool,
}

/// What became of the video's file ([`VideoViewer::file_job`]).
enum FileDone {
    Renamed { to: Result<PathBuf, String>, position_s: f64, playing: bool },
    Deleted(Result<(), String>),
}

/// How long a new name or the bin waits for the player to let go of the file. Tried after that all the same: Windows says what is wrong.
const FILE_FREE_WAIT: Duration = Duration::from_secs(20);

impl Drop for VideoViewer {
    fn drop(&mut self) {
        self.let_go_of_player();
    }
}

impl VideoViewer {
    /// Display only. The content-addressed cache path must keep its name.
    pub(super) fn device_title(&mut self, name: &str) {
        self.name_draft = name.chars().filter(|c| !c.is_control()).collect();
    }

    /// Opens a real `.mp4` video for playback (and optionally opens the Trim & Crop drawer immediately).
    pub fn open(ctx: &egui::Context, entry: Entry, edit_open: bool) -> Self {
        Self::begun(ctx, entry, edit_open, false)
    }

    /// [`VideoViewer::open`] with the real player and no sound (screenshots of a real video, tests): nothing reaches the speakers.
    pub fn open_silent(ctx: &egui::Context, entry: Entry, edit_open: bool) -> Self {
        Self::begun(ctx, entry, edit_open, true)
    }

    fn begun(ctx: &egui::Context, entry: Entry, edit_open: bool, silent: bool) -> Self {
        let path = entry
            .local
            .as_ref()
            .map(|l| l.path().to_path_buf())
            .unwrap_or_default();
        let meta = video_rec::meta_for(&path);
        let duration_s = entry
            .video_duration_s()
            .filter(|&d| d > 0.0)
            .or_else(|| meta.as_ref().map(|m| m.duration_s))
            .unwrap_or(0.0);
        let notes = if !entry.video_notes().is_empty() {
            entry.video_notes().to_string()
        } else {
            meta.as_ref().map(|m| m.notes.clone()).unwrap_or_default()
        };
        let favorite = entry.video_favorite() || meta.as_ref().is_some_and(|m| m.favorite);
        let people: Vec<(Option<String>, String)> = if !entry.people.is_empty() {
            entry.people.iter().map(|n| (None, n.clone())).collect()
        } else {
            meta.as_ref().map(|m| m.people.iter().map(|n| (None, n.clone())).collect()).unwrap_or_default()
        };
        let name_draft = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();

        // Spawn async lookup of who was in the instance (or enrich cached display names with user_ids for profile pictures).
        let people_job = if !entry.world_id.is_empty() && entry.taken > 0 {
            let wid = entry.world_id.clone();
            let inst = entry.instance.clone();
            let location = inst.as_ref().map(|i| format!("{wid}:{i}"));
            let taken = entry.taken;
            Job::spawn(ctx, move || {
                if cfg!(test) {
                    return Vec::new();
                }
                let from_vrcx = location.map(|l| orbiters_core::vrchat_accounts::instance_roster(&l, taken)).unwrap_or_default();
                let from_local: Vec<(Option<String>, String)> = crate::pages::sharing::who_was_there(None, &wid, inst.as_deref(), taken)
                    .into_iter()
                    .map(|p| (p.id, p.name))
                    .collect();
                super::gallery::merge_instance_roster(from_vrcx, from_local)
            })
        } else {
            Job::default()
        };

        let playback_ok = orbiters_video::can_play();
        let mut viewer = Self {
            entry,
            path: path.clone(),
            neighbours: (false, false),
            player: None,
            player_error: (!playback_ok).then(|| tr("In-app video playback is only available on Windows for now.").into()),
            texture: None,
            last_serial: 0,
            last_frame: None,
            state: PlayerState { duration_s, loading: playback_ok, ..Default::default() },
            volume: 1.0,
            muted: false,
            looping: false,
            full: None,
            source: None,
            origin: None,
            morph: None,
            lost: false,
            deleted: false,
            finished: false,
            window: Rect::NOTHING,
            poster: None,
            before: None,
            light: Backlight::default(),
            timeline: Timeline::default(),
            name_draft,
            renaming: false,
            notes_draft: notes.clone(),
            notes_saved: notes,
            notes_discard_armed: None,
            favorite,
            people,
            people_job,
            save_frame_job: Job::default(),
            file_job: Job::default(),
            leave_after_file: false,
            confirm_delete: false,
            edit_open: edit_open && playback_ok,
            trim_start_s: 0.0,
            trim_end_s: duration_s,
            start_seek: None,
            start_keeps: None,
            guide: FramingGuide::None,
            export_job: Job::default(),
            export_progress: Arc::new(AtomicU32::new(0)),
            export_cancel: None,
            last_saved_copy: None,
            status_note: None,
            fixture: false,
            reveal_note: false,
            silent,
        };
        if playback_ok {
            viewer.start_player(ctx, !edit_open);
        }
        viewer
    }

    /// Screenshots of a real video: where the player is now (none while it opens, or with none), read from the player itself, not from the last frame
    /// drawn, so a scene can wait for real playback before its picture.
    pub fn player_position(&self) -> Option<f64> {
        let state = self.player.as_ref()?.state();
        (!state.loading && state.error.is_none()).then_some(state.position_s)
    }

    /// Screenshots: whether a saved copy is still being made.
    pub fn exporting(&self) -> bool {
        self.export_job.running()
    }

    /// Creates a deterministic staged viewer for UI screenshot scenarios (no OS media decoding required).
    pub fn staged(ctx: &egui::Context, entry: Entry, edit_open: bool, guide: FramingGuide) -> Self {
        let path = entry.local.as_ref().map(|l| l.path().to_path_buf()).unwrap_or_else(|| PathBuf::from("2026-12-09 Cozy Cabin.mp4"));
        let (w, h) = (640usize, 360usize);
        let mut rgba = vec![0u8; w * h * 4];
        for y in 0..h {
            let fy = y as f32 / h as f32;
            for x in 0..w {
                let fx = x as f32 / w as f32;
                let idx = (y * w + x) * 4;
                // Warm twilight sky gradient + glowing horizon + silhouette hills (reads clearly like a VRChat scene).
                let hill = 0.68 + 0.07 * (fx * 5.2).sin() + 0.04 * (fx * 11.0).cos();
                let sun_d = ((fx - 0.52).powi(2) + (fy - 0.48).powi(2)).sqrt();
                let (r, g, b) = if fy > hill {
                    (22.0 + 14.0 * (1.0 - fy), 24.0 + 12.0 * (1.0 - fy), 38.0 + 18.0 * (1.0 - fy))
                } else {
                    let glow = (1.0 - (sun_d / 0.34).min(1.0)).powi(2);
                    (
                        34.0 + 140.0 * fy + 80.0 * glow,
                        42.0 + 78.0 * fy + 95.0 * glow,
                        96.0 + 55.0 * (1.0 - fy) + 45.0 * glow,
                    )
                };
                rgba[idx] = r.clamp(0.0, 255.0) as u8;
                rgba[idx + 1] = g.clamp(0.0, 255.0) as u8;
                rgba[idx + 2] = b.clamp(0.0, 255.0) as u8;
                rgba[idx + 3] = 255;
            }
        }
        let img = ColorImage::from_rgba_unmultiplied([w, h], &rgba);
        let tex = ctx.load_texture("video-viewer-staged", img, TextureOptions::LINEAR);
        let frame = Arc::new(DecodedFrame { serial: 1, seek: 0, pts_s: 8.4, width: w as u32, height: h as u32, rgba });
        let duration_s = entry.video_duration_s().unwrap_or(24.0).max(1.0);
        let name_draft = path.file_stem().and_then(|s| s.to_str()).unwrap_or("video").to_string(); // i18n: not shown (fallback stem in screenshot fixture)
        let notes = entry.video_notes().to_string();
        Self {
            people: entry.people.iter().map(|n| (None, n.clone())).collect(),
            favorite: entry.video_favorite(),
            entry,
            path,
            neighbours: (true, true),
            player: None,
            player_error: None,
            texture: Some(tex),
            last_serial: 1,
            last_frame: Some(frame),
            state: PlayerState {
                width: 1920,
                height: 1080,
                duration_s,
                fps: 60.0,
                has_audio: true,
                position_s: 8.4,
                playing: false,
                looping: false,
                ended: false,
                loading: false,
                error: None,
                notice: None,
                frame_serial: 1,
            },
            volume: 0.85,
            muted: false,
            looping: false,
            full: None,
            source: None,
            origin: None,
            morph: None,
            lost: false,
            deleted: false,
            finished: false,
            window: Rect::NOTHING,
            poster: None,
            before: None,
            light: Backlight::default(),
            timeline: Timeline::default(),
            name_draft,
            renaming: false,
            notes_draft: notes.clone(),
            notes_saved: notes,
            notes_discard_armed: None,
            people_job: Job::default(),
            save_frame_job: Job::default(),
            file_job: Job::default(),
            leave_after_file: false,
            confirm_delete: false,
            edit_open,
            trim_start_s: 2.5,
            trim_end_s: (duration_s - 3.0).max(6.0),
            start_seek: None,
            start_keeps: None,
            guide,
            export_job: Job::default(),
            export_progress: Arc::new(AtomicU32::new(0)),
            export_cancel: None,
            last_saved_copy: None,
            status_note: None,
            fixture: true,
            reveal_note: false,
            silent: true,
        }
    }

    fn playback_error(&self) -> Option<&str> {
        self.player_error.as_deref().or(self.state.error.as_deref())
    }

    fn can_play(&self) -> bool {
        (self.fixture || self.player.is_some()) && self.playback_error().is_none()
    }

    fn reset_frame_mailbox(&mut self) {
        self.last_serial = 0;
        self.last_frame = None;
        // (Its picture stays until the next one is there: no gap while it is opened again.)
        if let Some(shown) = self.texture.take() {
            self.poster = Some(shown);
        }
    }

    /// The player ends on its own thread. The window's never waits for it: it stood still for up to two seconds.
    fn let_go_of_player(&mut self) -> Option<LetGo> {
        self.player.take().map(VideoPlayer::let_go)
    }

    /// Does `work` with the file once the player let go of it.
    fn with_the_file(&mut self, ctx: &egui::Context, work: impl FnOnce() -> FileDone + Send + 'static) {
        let freed = self.let_go_of_player();
        let strip = self.timeline.let_go();
        self.file_job = Job::spawn(ctx, move || {
            if let Some(strip) = strip {
                strip.wait(FILE_FREE_WAIT);
            }
            if let Some(freed) = freed {
                freed.wait(FILE_FREE_WAIT);
            }
            work()
        });
    }

    fn file_done(&mut self, ctx: &egui::Context, done: Option<FileDone>, outcome: &mut ViewerOutcome) {
        match done {
            Some(FileDone::Renamed { to, position_s, playing }) => {
                match to {
                    Ok(new_path) => {
                        self.path = new_path.clone();
                        self.entry.key = new_path.to_string_lossy().into();
                        if let Some(Local::Video { path, .. }) = self.entry.local.as_mut() {
                            *path = new_path;
                        }
                        self.status_note = Some((false, tr("Video renamed.").into()));
                        outcome.changed = true;
                    }
                    Err(e) => self.status_note = Some((true, e)),
                }
                self.name_draft = self.path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
                if orbiters_video::can_play() && !self.leave_after_file {
                    self.start_player(ctx, playing);
                    if let Some(p) = self.player.as_ref().filter(|_| position_s > 0.05) {
                        p.seek(position_s);
                    }
                }
            }
            Some(FileDone::Deleted(Ok(()))) => {
                outcome.changed = true;
                outcome.closed = true;
                self.deleted = true;
            }
            Some(FileDone::Deleted(Err(e))) => {
                self.status_note = Some((true, tr!("Could not delete video: {error}", error = e)));
                // Said, not left behind: the person may think it is gone.
                self.leave_after_file = false;
                self.start_player(ctx, false);
            }
            // The job died: the video as it was.
            None => self.start_player(ctx, false),
        }
        outcome.closed |= std::mem::take(&mut self.leave_after_file);
    }

    fn start_player(&mut self, ctx: &egui::Context, autoplay: bool) {
        if self.fixture {
            return;
        }
        self.let_go_of_player();
        self.player_error = None;
        // Reset frame mailbox and serial for each player generation so reopening after rename never ignores frame 1.
        self.reset_frame_mailbox();
        if !orbiters_video::can_play() {
            self.player_error = Some(tr("In-app video playback is only available on Windows for now.").into());
            self.state.loading = false;
            self.state.playing = false;
            return;
        }
        let sink: Option<Arc<dyn AudioSink>> = (!self.silent).then(|| {
            let sink: Arc<dyn AudioSink> = Arc::new(SoundAudioSink(orbiters_sound::PcmStream::start()));
            sink.set_volume(self.volume);
            sink.set_muted(self.muted);
            sink
        });
        let repaint_ctx = ctx.clone();
        let on_frame = Arc::new(move || repaint_ctx.request_repaint());
        match VideoPlayer::open(self.path.clone(), autoplay, sink, on_frame) {
            Ok(p) => {
                crate::cleared_memory::after_a_new_device();
                p.set_loop(self.looping);
                self.state = p.state();
                self.player = Some(p);
            }
            Err(e) => {
                self.player_error = Some(format!("{e:#}"));
                self.state.loading = false;
                self.state.playing = false;
            }
        }
    }

    /// Updates state and texture from the background decoder without blocking the UI thread.
    fn poll(&mut self, ctx: &egui::Context, outcome: &mut ViewerOutcome) {
        if let Some(found) = self.people_job.take() {
            if !found.is_empty() {
                if self.people.is_empty() {
                    self.people = found;
                } else {
                    for (uid, name) in &mut self.people {
                        if uid.is_none() {
                            if let Some((Some(found_id), _)) = found.iter().find(|(_, n)| n.eq_ignore_ascii_case(name)) {
                                *uid = Some(found_id.clone());
                            }
                        }
                    }
                }
            }
        }
        if let Some(done) = self.file_job.take() {
            self.file_done(ctx, Some(done), outcome);
        } else if self.file_job.died() {
            self.file_done(ctx, None, outcome);
        }
        if let Some(res) = self.save_frame_job.take() {
            match res {
                Ok(()) => {
                    self.status_note = Some((false, tr("Saved frame to VRChat pictures.").into()));
                    outcome.changed = true;
                }
                Err(e) => {
                    self.status_note = Some((true, tr!("Could not save frame: {error}", error = e)));
                }
            }
        }
        if let Some(res) = self.export_job.take() {
            self.export_cancel = None;
            self.reveal_note = true;
            match res {
                Ok(saved) => {
                    self.last_saved_copy = Some(saved.path.clone());
                    let msg = if saved.stream_copied || saved.smart_trimmed {
                        tr("Saved trimmed copy (lossless).")
                    } else {
                        tr("Saved edited video copy.")
                    };
                    self.status_note = Some((false, msg.into()));
                    outcome.changed = true;
                }
                Err(e) => {
                    if e.is_empty() {
                        self.status_note = Some((false, tr("Export cancelled.").into()));
                    } else {
                        self.status_note = Some((true, tr!("Could not export video: {error}", error = e)));
                    }
                }
            }
        }
        if let Some(player) = &self.player {
            self.state = player.state();
            if self.state.duration_s > 0.0 && (self.trim_end_s <= 0.0 || self.trim_end_s > self.state.duration_s) {
                self.trim_end_s = self.state.duration_s;
            }
            if let Some(frame) = player.take_latest_frame(self.last_serial) {
                self.last_serial = frame.serial;
                if let Some(start) = snapped_start(self.start_seek, &frame, self.trim_end_s) {
                    self.trim_start_s = start;
                    if let Some(kept) = self.start_keeps.take() {
                        self.trim_end_s = (start + kept).min(self.state.duration_s);
                    }
                    self.start_seek = None;
                }
                let image = ColorImage::from_rgba_unmultiplied([frame.width as usize, frame.height as usize], &frame.rgba);
                match self.texture.as_mut() {
                    Some(tex) => tex.set(image, TextureOptions::LINEAR),
                    None => self.texture = Some(ctx.load_texture("video-viewer-frame", image, TextureOptions::LINEAR)),
                }
                self.last_frame = Some(frame);
            }
            if self.state.playing && self.state.error.is_none() {
                ctx.request_repaint_after(Duration::from_millis(16));
            }
        }
    }

    fn save_notes_if_changed(&mut self, outcome: &mut ViewerOutcome) -> bool {
        let fixture = self.fixture;
        self.save_notes_with(outcome, &mut |path, notes| {
            if fixture {
                return Ok(());
            }
            let notes = notes.to_string();
            video_rec::update_video_meta(path, |m| m.notes = notes).map(|_| ())
        })
    }

    /// Saves a changed note draft through `write`; false when it could not be saved (the draft is kept and the error
    /// shown, so the user can retry without losing their note).
    fn save_notes_with(&mut self, outcome: &mut ViewerOutcome, write: &mut dyn FnMut(&Path, &str) -> anyhow::Result<()>) -> bool {
        // (While its file gets a new name they stay a draft: saved on leaving, or when they are next left.)
        if self.notes_draft == self.notes_saved || self.file_job.running() {
            return true;
        }
        let next_notes = self.notes_draft.clone();
        if let Err(e) = write(&self.path, &next_notes) {
            self.status_note = Some((true, tr!("Could not save video details: {error}", error = format!("{e:#}"))));
            return false;
        }
        self.notes_saved = next_notes;
        self.notes_discard_armed = None;
        if let Some(Local::Video { notes, .. }) = self.entry.local.as_mut() {
            *notes = self.notes_saved.clone();
        }
        outcome.changed = true;
        true
    }

    /// Before the viewer is closed or steps to a neighbour: save the note draft. If it cannot be saved, the viewer stays
    /// open with the draft and says so; leaving again with the same draft discards it, as that message says.
    fn settle_notes_before_leaving(&mut self, outcome: &mut ViewerOutcome) {
        let fixture = self.fixture;
        self.settle_notes_with(outcome, &mut |path, notes| {
            if fixture {
                return Ok(());
            }
            let notes = notes.to_string();
            video_rec::update_video_meta(path, |m| m.notes = notes).map(|_| ())
        });
    }

    fn settle_notes_with(&mut self, outcome: &mut ViewerOutcome, write: &mut dyn FnMut(&Path, &str) -> anyhow::Result<()>) {
        if self.file_job.running() && (outcome.closed || outcome.step.is_some()) {
            // Its file is being renamed or thrown away: what came of it is told, and the notes go to its new name.
            self.leave_after_file |= outcome.closed;
            (outcome.closed, outcome.step) = (false, None);
            return;
        }
        if !outcome.closed && outcome.step.is_none() {
            return;
        }
        if self.save_notes_with(outcome, write) {
            return;
        }
        if self.notes_discard_armed.as_deref() == Some(self.notes_draft.as_str()) {
            // Second leave with the same unsaved draft, after the message said this discards it.
            self.notes_discard_armed = None;
            return;
        }
        let error = self.status_note.as_ref().map(|(_, m)| m.clone()).unwrap_or_default();
        self.status_note = Some((true, tr!("{error} Your note is still here: close again to discard it.", error = error)));
        self.notes_discard_armed = Some(self.notes_draft.clone());
        outcome.closed = false;
        outcome.step = None;
    }

    fn toggle_favorite(&mut self, outcome: &mut ViewerOutcome) {
        if self.file_job.running() {
            return;
        }
        let next_fav = !self.favorite;
        if !self.fixture {
            if let Err(e) = video_rec::update_video_meta(&self.path, |m| m.favorite = next_fav) {
                self.status_note = Some((true, tr!("Could not save video details: {error}", error = format!("{e:#}"))));
                return;
            }
        }
        self.favorite = next_fav;
        if let Some(Local::Video { favorite, .. }) = self.entry.local.as_mut() {
            *favorite = self.favorite;
        }
        outcome.changed = true;
    }

    fn commit_rename(&mut self, ctx: &egui::Context) {
        self.renaming = false;
        let desired = self.name_draft.trim().to_string();
        if desired.is_empty() || self.fixture || self.file_job.running() {
            return;
        }
        let cur_stem = self.path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
        if desired == cur_stem {
            return;
        }
        // Windows renames no file that is open: renamed once the player let go, then opened again at the same position.
        let (path, position_s, playing) = (self.path.clone(), self.state.position_s, self.state.playing);
        self.with_the_file(ctx, move || FileDone::Renamed { to: video_rec::rename_video(&path, &desired).map_err(|e| format!("{e:#}")), position_s, playing });
    }

    fn save_current_frame(&mut self, ctx: &egui::Context) {
        if self.save_frame_job.running() {
            return;
        }
        let Some(frame) = self.last_frame.clone() else {
            self.status_note = Some((true, tr("No video frame is ready to save yet.").into()));
            return;
        };
        if self.fixture {
            self.status_note = Some((false, tr("Saved frame to VRChat pictures.").into()));
            return;
        }
        // Snapshot the exact displayed `Arc<DecodedFrame>` onto a worker thread so PNG encoding never stalls the UI.
        let world_id = self.entry.world_id.clone();
        let world_name = self.entry.world_name.clone();
        let taken = self.entry.taken;
        self.status_note = Some((false, tr("Saving frame…").into()));
        self.save_frame_job = Job::spawn(ctx, move || {
            let img = orbiters_ui::photo::Rgba8 {
                width: frame.width,
                height: frame.height,
                pixels: frame.rgba.clone(),
            };
            super::editor::files::save_video_frame(&world_id, &world_name, taken, &img)
                .map(|_| ())
                .map_err(|e| format!("{e:#}"))
        });
    }

    fn start_export(&mut self, ctx: &egui::Context, quality: VideoQuality) {
        // Not before the start handle's frame is shown: the copy starts at the frame the person sees (REC-09).
        if self.export_job.running() || self.fixture || !self.can_play() || self.start_seek.is_some() {
            return;
        }
        let source = self.path.clone();
        let dur = self.state.duration_s.max(0.1);
        let start_s = self.trim_start_s.clamp(0.0, dur);
        let end_s = self.trim_end_s.clamp((start_s + 0.04).min(dur), dur);
        let guide = self.guide;
        let prog = self.export_progress.clone();
        prog.store(0, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.export_cancel = Some(cancel.clone());
        let repaint = ctx.clone();
        self.status_note = None;
        self.last_saved_copy = None;
        self.export_job = Job::spawn(ctx, move || {
            let saved = export_edited_video(
                &source,
                VideoEditOptions {
                    start_s,
                    end_s: Some(end_s),
                    guide,
                    crop_norm: None,
                    prefer_stream_copy: true,
                    quality,
                    cancel: Some(cancel),
                },
                |p| {
                    prog.store((p.clamp(0.0, 1.0) * 1000.0) as u32, Ordering::Relaxed);
                    repaint.request_repaint();
                },
            )
            .map_err(|e| if is_edit_cancelled(&e) { String::new() } else { format!("{e:#}") })?;
            // Register inherited metadata (including favourite, note, people) and generate thumbnail off-thread
            // BEFORE reporting completion, so closing the viewer mid-export never orphans the copy's metadata.
            video_rec::remember_edited_video(&source, &saved);
            Ok(saved)
        });
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context, outcome: &mut ViewerOutcome) {
        let typing = ctx.egui_wants_keyboard_input() || ctx.memory(|m| m.focused().is_some()) || self.renaming;
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.renaming {
                self.renaming = false;
                return;
            }
            if self.confirm_delete {
                self.confirm_delete = false;
                return;
            }
            if self.full.take().is_some() {
                return;
            }
            if !typing {
                outcome.closed = true;
                return;
            }
        }
        if typing {
            return;
        }
        let (space, left, right, shift, comma, period, key_m, key_l, key_f) = ctx.input(|i| {
            (
                i.key_pressed(Key::Space),
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
                i.modifiers.shift,
                i.key_pressed(Key::Comma),
                i.key_pressed(Key::Period),
                i.key_pressed(Key::M),
                i.key_pressed(Key::L),
                i.key_pressed(Key::F),
            )
        });
        // Gallery neighbour stepping works even when playback is unavailable on non-Windows.
        if shift && left && self.neighbours.0 {
            outcome.step = Some(-1);
            return;
        }
        if shift && right && self.neighbours.1 {
            outcome.step = Some(1);
            return;
        }
        if !self.can_play() {
            return;
        }
        if space {
            if let Some(p) = &self.player {
                p.toggle_play();
            } else if self.fixture {
                self.state.playing = !self.state.playing;
            }
        }
        if left {
            let target = (self.state.position_s - 5.0).max(0.0);
            if let Some(p) = &self.player {
                p.seek(target);
            } else if self.fixture {
                self.state.position_s = target;
            }
        } else if right {
            let target = (self.state.position_s + 5.0).min(self.state.duration_s.max(0.0));
            if let Some(p) = &self.player {
                p.seek(target);
            } else if self.fixture {
                self.state.position_s = target;
            }
        }
        if comma {
            if let Some(p) = &self.player {
                p.step_frame(-1);
            }
        }
        if period {
            if let Some(p) = &self.player {
                p.step_frame(1);
            }
        }
        if key_m {
            self.muted = !self.muted;
            if let Some(p) = &self.player {
                p.set_muted(self.muted);
            }
        }
        if key_l {
            self.looping = !self.looping;
            if let Some(p) = &self.player {
                p.set_loop(self.looping);
            }
        }
        if key_f {
            self.toggle_full(ctx);
        }
    }

    /// Opens out of `origin` (its card's picture, whose corners have `radius`), and closes back into it.
    pub fn from(mut self, origin: Rect, radius: f32) -> Self {
        self.origin = Some((origin, radius));
        self
    }

    /// Takes the place of `old`, whose video it follows: in the same window, full screen if that was.
    pub fn instead_of(mut self, mut old: VideoViewer) -> Self {
        self.before = old.texture.take().or(old.poster.take()).or(old.before.take());
        self.full = old.full.take();
        self.morph = old.morph.take();
        self.origin = old.origin;
        self.window = old.window;
        self
    }

    /// Takes the place of a window of another kind at `window`.
    pub fn in_place_of(mut self, window: Rect, radius: f32) -> Self {
        self.morph = Some(Morph::replacing(Self::new_id(), window, radius));
        self
    }

    fn new_id() -> Id {
        Id::unique(("video-window", OPENED.fetch_add(1, Ordering::Relaxed)))
    }

    /// The card it closes into, where it is now.
    pub fn set_origin(&mut self, origin: Rect) {
        self.lost = false;
        if let Some(m) = self.morph.as_mut() {
            m.set_origin(origin);
        }
        self.origin = self.origin.map(|(_, r)| (origin, r));
    }

    /// Its card is nowhere to be seen: it closes where it is, fading.
    pub fn lose_origin(&mut self) {
        self.lost = true;
        self.source = None;
    }

    /// It was drawn, or takes the place of a window that was.
    pub fn opened(&self) -> bool {
        self.morph.is_some()
    }

    /// Whether its card is under the window (which draws it as it leaves and lands): the page leaves it out until it landed.
    pub fn hides_source(&self) -> bool {
        self.morph.is_some() && !self.finished
    }

    /// Where its window is, for one that takes its place.
    pub fn window(&self) -> Rect {
        self.window
    }

    /// Its window goes back into its card.
    pub fn closing(&self) -> bool {
        self.morph.as_ref().is_some_and(Morph::is_closing)
    }

    fn toggle_full(&mut self, ctx: &egui::Context) {
        if self.full.take().is_none() {
            self.full = Some(FullScreen::enter(ctx));
        }
    }

    /// The video's size in pixels, as well as it is known by now.
    fn shape(&self) -> egui::Vec2 {
        if self.state.width > 0 && self.state.height > 0 {
            return vec2(self.state.width as f32, self.state.height as f32);
        }
        if let Some([w, h]) = self.entry.size.filter(|s| s[0] > 0 && s[1] > 0) {
            return vec2(w as f32, h as f32);
        }
        // (A small picture of it: its shape, at the size of a video.)
        self.texture.as_ref().or(self.poster.as_ref()).map_or(vec2(1920.0, 1080.0), |t| t.size_vec2() * (1920.0 / t.size_vec2().max_elem().max(1.0)))
    }

    /// Draws the video lightbox over the page and returns actions for `gallery.rs`.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        cx: &mut Cx,
        person_picture: &mut dyn FnMut(Option<&str>, &str) -> Option<TextureHandle>,
    ) -> ViewerOutcome {
        let mut outcome = ViewerOutcome::default();
        let ctx = ui.ctx().clone();
        self.poll(&ctx, &mut outcome);
        if !self.closing() {
            self.handle_shortcuts(&ctx, &mut outcome);
        }
        if self.full.as_mut().is_some_and(FullScreen::left) {
            self.full = None;
        }
        let landed = self.show_window(ui, cx, &mut outcome, person_picture);
        if self.closing() {
            outcome.step = None;
        } else {
            self.settle_notes_before_leaving(&mut outcome);
            if outcome.closed {
                self.close();
            }
        }
        outcome.closed = landed;
        outcome
    }

    /// Starts back into its card; [`ViewerOutcome::closed`] says when it is there.
    fn close(&mut self) {
        self.full = None;
        if let Some(p) = &self.player {
            p.pause();
        }
        if let Some(m) = self.morph.as_mut() {
            m.close();
        }
    }

    /// The window, or the video full screen; true once it landed back on its card.
    fn show_window(
        &mut self,
        ui: &mut Ui,
        cx: &mut Cx,
        outcome: &mut ViewerOutcome,
        person_picture: &mut dyn FnMut(Option<&str>, &str) -> Option<TextureHandle>,
    ) -> bool {
        let ctx = ui.ctx().clone();
        let viewport = ctx.content_rect();
        let page = Rect::from_min_max(pos2(viewport.left(), viewport.top() + super::TITLE_H), viewport.max);
        let shape = self.shape();
        let editing = self.edit_open && self.can_play();
        // (The arrows' room is kept without them: a copy saved beside the video brings one, and the window stays as it is.)
        let to = layout(Rect::from_min_max(page.min + vec2(68.0, 12.0), page.max - vec2(68.0, 24.0)), shape, editing);

        let origin = self.origin;
        let morph = self.morph.get_or_insert_with(|| {
            let (origin, radius) = origin.unwrap_or((Rect::from_center_size(to.window.center(), to.window.size() * 0.92), viewer::RADIUS));
            Morph::new(Self::new_id(), origin, radius)
        });
        if self.lost || self.deleted {
            morph.lose_origin();
        }
        morph.riding(self.source.is_some());
        let f = morph.frame(&ctx, to.window);
        let (wid, closing) = (morph.id(), morph.is_closing());
        let picture = morph.part(&ctx, "picture", to.picture, &f);
        self.finished = f.closed;
        self.window = f.rect;

        // From the window to the whole screen, and back.
        let whole = anim::toggle(&ctx, wid.with("whole"), self.full.is_some(), Spring::EXPAND);
        let on_screen = whole.clamp(0.0, 1.0);
        let picture = viewer::lerp_rect(picture, viewer::contain(viewport, shape.x / shape.y), whole.max(0.0));
        let radius = (PICTURE_RADIUS + (morph_radius(origin) - PICTURE_RADIUS) * (1.0 - f.t.clamp(0.0, 1.0))) * (1.0 - on_screen);

        let still = cx.snap.settings.reduce_motion || crate::appearance::system_reduces_motion() || orbiters_ui::is_plain();
        let lit = !still && on_screen < 0.99 && crate::win_cover::is_shown(&ctx);
        if still {
            self.light.clear();
        } else if lit {
            if let Some(frame) = &self.last_frame {
                self.light.follow(frame);
            }
            self.light.advance(&ctx);
        }

        let source = self.source.take();
        let mut reopen = false;
        let covers = if self.full.is_some() || on_screen > 0.0 { viewport } else { page };
        orbiters_ui::front::window(&ctx, wid.with("area"), Order::Foreground, closing, if on_screen > 0.0 { viewport } else { f.rect }).fixed_pos(covers.min).fade_in(false).show(&ctx, |ui| {
            ui.set_min_size(covers.size());
            let backdrop = ui.interact(covers, wid.with("backdrop"), Sense::click());
            if on_screen < 0.999 {
                let over = ui.painter().with_clip_rect(viewport);
                let behind = viewer::paint_backdrop(&over, viewport, &f);
                if !closing && widgets::pressed(&backdrop) && !f.rect.contains(backdrop.interact_pointer_pos().unwrap_or_default()) {
                    outcome.closed = true;
                }
                // Its card, riding under it near the card's place.
                if let Some(src) = source.as_ref().filter(|_| f.source > 0.001) {
                    let ride = morph::ride(src.home, src.picture, picture, f.landing);
                    let mut su = ui.new_child(UiBuilder::new().max_rect(src.home).id_salt(wid.with("source")));
                    su.set_clip_rect(ride.inverse() * viewport);
                    su.multiply_opacity(f.source);
                    su.with_visual_transform(ride, |su| (src.paint)(su, cx));
                }
                // Pressed again on its way back: it opens again from where it is.
                if widgets::pressed(&ui.interact(f.rect, wid.with("surface"), Sense::click())) && closing {
                    reopen = true;
                }
                let pane = viewer::paint_surface(ui.painter(), behind, &f);
                let _words = theme::wear(&pane.tokens());
                let mut wu = ui.new_child(UiBuilder::new().max_rect(f.rect).id_salt(wid.with("window")));
                wu.multiply_opacity(f.shape * (1.0 - on_screen));
                if lit {
                    let inside = paint::squircle_points(f.rect, theme::squircle(f.radius));
                    self.light.paint(wu.painter(), picture, &inside, viewer::smoothstep(0.35, 1.0, f.t));
                }
                wu.multiply_opacity(f.content);
                if closing || f.content < 0.5 || self.full.is_some() {
                    // (Out of reach, not greyed: it fades on its own.)
                    let alpha = wu.opacity();
                    wu.disable();
                    wu.set_opacity(alpha);
                }
                self.show_neighbours(&mut wu, viewport, outcome);
                wu.set_clip_rect(f.rect.intersect(wu.clip_rect()));
                // At their places in the open window, carried by its lower left and its upper right corner.
                self.paint_transport_bar(&mut wu, to.bar.translate(f.rect.left_bottom() - to.window.left_bottom()), false);
                let mut side = wu.new_child(UiBuilder::new().max_rect(to.side.translate(f.rect.right_top() - to.window.right_top())).id_salt("video-viewer-side"));
                self.show_inspector(&mut side, cx, outcome, person_picture);
                orbiters_ui::retro::over_window(&ui.painter().clone(), f.rect, f.radius);
            }
            if on_screen > 0.0 {
                ui.painter().rect_filled(viewport, 0.0, theme::alpha(Color32::BLACK, on_screen));
            }
            let mut pu = ui.new_child(UiBuilder::new().max_rect(picture).id_salt(wid.with("stage")));
            pu.multiply_opacity(f.shape);
            if closing {
                let alpha = pu.opacity();
                pu.disable();
                pu.set_opacity(alpha);
            }
            self.paint_video_stage(&mut pu, picture, radius, f.content, cx);
            if self.full.is_some() {
                self.show_full_controls(ui, viewport, on_screen);
            }
        });
        if reopen && !f.closed && !self.deleted {
            if let Some(m) = self.morph.as_mut() {
                m.reopen();
            }
        }
        f.closed
    }

    /// Gallery neighbour chevrons on the backdrop's edges.
    fn show_neighbours(&mut self, ui: &mut Ui, viewport: Rect, outcome: &mut ViewerOutcome) {
        for (there, x, glyph, label, step) in [
            (self.neighbours.0, viewport.left() + 34.0, icons::CARET_LEFT, mark("Previous"), -1),
            (self.neighbours.1, viewport.right() - 34.0, icons::CARET_RIGHT, mark("Next"), 1),
        ] {
            let r = Rect::from_center_size(pos2(x, viewport.center().y), vec2(44.0, 44.0));
            if there && IconButton::new(glyph, label).size(44.0, 20.0).backdrop(theme::black(0.45)).show_at(ui, r).clicked() {
                outcome.step = Some(step);
            }
        }
    }

    /// Full screen: the controls over the picture's bottom, gone (and the pointer with them) a moment after it was last moved while it plays.
    fn show_full_controls(&mut self, ui: &mut Ui, viewport: Rect, on_screen: f32) {
        let bar = Rect::from_center_size(pos2(viewport.center().x, viewport.bottom() - 24.0 - (BAR + 16.0) * 0.5), vec2((viewport.width() - 48.0).min(960.0), BAR + 16.0));
        let held = ui.input(|i| i.pointer.hover_pos().is_some_and(|p| bar.contains(p)));
        let playing = self.state.playing;
        let on = self.full.as_mut().is_some_and(|full| full.controls(playing, held));
        let k = anim::toggle(ui.ctx(), Id::unique("video-viewer-full-controls"), on, Spring::SOFT).clamp(0.0, 1.0);
        if !on {
            ui.ctx().set_cursor_icon(CursorIcon::None);
        }
        if k < 0.01 {
            return;
        }
        let mut bu = ui.new_child(UiBuilder::new().max_rect(bar).id_salt("video-viewer-full-bar"));
        bu.multiply_opacity(k * on_screen);
        // (A picture's own ground, dark under light words whatever the window is made of.)
        orbiters_ui::surface::cover_rounded(bu.painter(), bar, 18.0, theme::alpha(theme::ink_950(), 0.78));
        self.paint_transport_bar(&mut bu, bar.shrink2(vec2(16.0, 8.0)), true);
    }

    /// The video in `rect`, which has its shape: the frame shown last, over the card's picture until the first is there.
    fn paint_video_stage(&mut self, ui: &mut Ui, rect: Rect, radius: f32, content: f32, cx: &mut Cx) {
        let ctx = ui.ctx().clone();
        let radii = [radius; 4];
        let can_play = self.can_play();
        let p = ui.painter().clone();
        let id = self.morph.as_ref().map_or(Id::NULL, Morph::id).with(&self.entry.key);
        let own = self.texture.as_ref().or(self.poster.as_ref());
        let shown = feedback::loaded(&ctx, id.with("shown"), own.is_some());
        if shown < 0.99 {
            match &self.before {
                Some(before) => feedback::cover(&p, rect, radii, before, 1.0, 1.0),
                None => feedback::fill_corners(&p, rect, radii, theme::ink_800()),
            }
        } else {
            self.before = None;
        }
        if let Some(tex) = self.texture.as_ref().or(self.poster.as_ref()) {
            feedback::cover(&p, rect, radii, tex, 1.0, shown);
        }
        let mut words = p.clone();
        words.multiply_opacity(content);

        if let Some(err) = self.playback_error().map(str::to_owned) {
            feedback::fill_corners(&words, rect, radii, theme::black(0.72));
            widgets::text(
                &words,
                rect.center() - vec2(0.0, 30.0),
                Align2::CENTER_CENTER,
                &Txt::new(tr("Could not play this video"), 15.0).weight(weight::SEMIBOLD).color(Color32::WHITE),
            );
            let job = Txt::new(err, 12.5).color(theme::white(0.7)).line_height(18.0).job((rect.width() - 48.0).max(160.0));
            let galley = words.layout_job(job);
            words.galley(pos2(rect.center().x - galley.size().x * 0.5, rect.center().y - 12.0), galley.clone(), theme::white(0.7));
            let open_btn = Button::new(tr("Open in system player")).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Secondary).size(Size::Sm);
            let bw = open_btn.desired_width(ui).min(rect.width() - 32.0);
            let br = Rect::from_center_size(pos2(rect.center().x, rect.center().y + galley.size().y + 18.0), vec2(bw, 34.0));
            let mut bu = ui.new_child(UiBuilder::new().max_rect(br).id_salt("video-viewer-elsewhere"));
            bu.multiply_opacity(content);
            if open_btn.show_at(&mut bu, br).clicked() && !self.fixture {
                let res = crate::controller::open_path(&self.path);
                cx.run(&ctx, res);
            }
            return;
        }

        let stage_resp = ui.interact(rect, Id::unique("video-viewer-stage"), Sense::click());
        if stage_resp.clicked() && can_play {
            if let Some(p) = &self.player {
                p.toggle_play();
            } else if self.fixture {
                self.state.playing = !self.state.playing;
            }
        }
        if can_play {
            stage_resp.on_hover_cursor(CursorIcon::PointingHand);
        }

        if self.texture.is_some() {
            // Live crop / framing guide preview over the video picture when a guide is active in Edit mode.
            if self.edit_open && self.full.is_none() && self.guide.is_active() {
                paint_crop_guide(&words, rect, self.state.width.max(16), self.state.height.max(16), self.guide);
            }

            // Centered play disc while paused — hidden during Edit mode so it never obscures the crop preview.
            if !self.state.playing && !self.edit_open && can_play {
                super::gallery::paint_play_badge(&words, rect, 28.0, 0.0);
            }
        } else if own_is_missing(&self.poster, &self.before) {
            widgets::text(&words, rect.center(), Align2::CENTER_CENTER, &Txt::new(tr("Loading video…"), 13.5).color(theme::fg_3()));
        }
    }

    /// What was done on the timeline of Trim & crop: the frame it is about is shown.
    fn trim(&mut self, act: Act) {
        let show = |v: &mut Self, t: f64, start: bool| {
            if let Some(p) = &v.player {
                let tag = p.seek_tagged(t);
                v.start_seek = start.then_some(tag);
            } else if v.fixture {
                v.state.position_s = t;
            }
        };
        let kept = self.start_keeps.take();
        match act {
            Act::Start(t) => {
                self.trim_start_s = t;
                show(self, t, true);
            }
            Act::End(t) => {
                self.trim_end_s = t;
                show(self, t, false);
            }
            Act::Slide(t) => {
                let kept = kept.unwrap_or(self.trim_end_s - self.trim_start_s);
                (self.trim_start_s, self.trim_end_s) = (t, t + kept);
                self.start_keeps = self.player.is_some().then_some(kept);
                show(self, t, true);
            }
            Act::Seek(t) => {
                // (The start keeps the frame it asked for.)
                if self.start_seek.is_none() {
                    show(self, t, false);
                } else if let Some(p) = &self.player {
                    p.seek(t);
                    self.start_seek = None;
                }
            }
        }
    }

    fn paint_transport_bar(&mut self, ui: &mut Ui, rect: Rect, fullscreen_bar: bool) {
        let can_play = self.can_play();
        let dur = self.state.duration_s.max(0.001);
        let pos = self.state.position_s.clamp(0.0, dur);
        let editing = self.edit_open && can_play && !fullscreen_bar;
        let row_y = rect.bottom() - 34.0;
        if editing {
            self.trim_start_s = self.trim_start_s.clamp(0.0, (dur - timeline::SHORTEST).max(0.0));
            self.trim_end_s = self.trim_end_s.clamp((self.trim_start_s + timeline::SHORTEST).min(dur), dur);
            let line = Rect::from_min_size(rect.min, vec2(rect.width(), timeline::HEIGHT));
            let times = Times { start: self.trim_start_s, end: self.trim_end_s, now: pos, length: dur, frame: 1.0 / if self.state.fps > 1.0 { self.state.fps } else { 30.0 } };
            let shape = self.shape();
            let path = (!self.fixture && !self.file_job.running()).then_some(&self.path);
            let still = self.texture.as_ref().filter(|_| self.fixture);
            if let Some(act) = self.timeline.show(ui, line, &times, shape.x / shape.y, path, still) {
                self.trim(act);
            }
        } else {
            let scrub_rect = Rect::from_min_size(rect.min, vec2(rect.width(), 26.0));
            let track = Rect::from_center_size(scrub_rect.center(), vec2(scrub_rect.width(), 6.0));
            let resp = ui.interact(scrub_rect, Id::unique("video-viewer-scrubber"), if can_play { Sense::click_and_drag() } else { Sense::hover() });
            if can_play {
                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                if resp.is_pointer_button_down_on() || resp.dragged() {
                    if let Some(pt) = resp.interact_pointer_pos() {
                        let target = ((pt.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0) as f64 * dur;
                        if let Some(p) = &self.player {
                            p.seek(target);
                        } else if self.fixture {
                            self.state.position_s = target;
                        }
                    }
                }
            }
            let p = ui.painter();
            p.rect_filled(track, theme::radius(3.0), theme::white(if can_play { 0.12 } else { 0.06 }));
            if can_play {
                let x = track.left() + track.width() * (pos / dur).clamp(0.0, 1.0) as f32;
                p.rect_filled(Rect::from_min_max(track.min, pos2(x, track.bottom())), theme::radius(3.0), theme::accent());
                p.circle_filled(pos2(x, track.center().y), 6.5, Color32::WHITE);
            }
        }

        // Bottom row of transport: play/pause, step back/forward, timecode, mute + volume, loop, fullscreen.
        let btn_sz = 34.0;
        let mut x = rect.left();

        ui.add_enabled_ui(can_play, |ui| {
            let play_r = Rect::from_min_size(pos2(x, row_y), vec2(btn_sz, btn_sz));
            let (play_icon, play_lbl) = if self.state.playing { (icons::PAUSE, mark("Pause")) } else { (icons::PLAY, mark("Play")) };
            if IconButton::new(play_icon, play_lbl).size(btn_sz, 17.0).backdrop(theme::white(0.08)).show_at(ui, play_r).clicked() {
                if let Some(pl) = &self.player {
                    pl.toggle_play();
                } else if self.fixture {
                    self.state.playing = !self.state.playing;
                }
            }
            x += btn_sz + 6.0;

            let step_back_r = Rect::from_min_size(pos2(x, row_y), vec2(32.0, btn_sz));
            if IconButton::new(icons::SKIP_BACK, mark("Previous frame")).size(32.0, 15.0).show_at(ui, step_back_r).clicked() {
                if let Some(pl) = &self.player {
                    pl.step_frame(-1);
                }
            }
            x += 34.0;

            let step_fwd_r = Rect::from_min_size(pos2(x, row_y), vec2(32.0, btn_sz));
            if IconButton::new(icons::SKIP_FORWARD, mark("Next frame")).size(32.0, 15.0).show_at(ui, step_fwd_r).clicked() {
                if let Some(pl) = &self.player {
                    pl.step_frame(1);
                }
            }
            x += 40.0;

            // Show sub-second precision when editing or paused so frame steps always visibly change the readout.
            let time_str = if self.edit_open || !self.state.playing {
                format!("{} / {}", format_precise_time(pos), format_precise_time(self.state.duration_s))
            } else {
                format!("{} / {}", format_time(pos), format_time(self.state.duration_s))
            };
            widgets::text(
                ui.painter(),
                pos2(x, row_y + btn_sz * 0.5),
                Align2::LEFT_CENTER,
                &Txt::new(time_str, 12.5).color(theme::fg_2()),
            );

            // Right-aligned controls: fullscreen, loop, volume slider, mute.
            let mut rx = rect.right();
            let fs_r = Rect::from_min_size(pos2(rx - btn_sz, row_y), vec2(btn_sz, btn_sz));
            let (fs_icon, fs_lbl) = if fullscreen_bar { (icons::CORNERS_IN, mark("Exit fullscreen")) } else { (icons::CORNERS_OUT, mark("Fullscreen")) };
            if IconButton::new(fs_icon, fs_lbl).size(btn_sz, 16.0).show_at(ui, fs_r).clicked() {
                self.toggle_full(ui.ctx());
            }
            rx -= btn_sz + 4.0;

            let loop_r = Rect::from_min_size(pos2(rx - btn_sz, row_y), vec2(btn_sz, btn_sz));
            let loop_btn = if self.looping {
                IconButton::new(icons::ARROW_CLOCKWISE, mark("Loop video")).size(btn_sz, 16.0).backdrop(theme::alpha(theme::accent(), 0.25))
            } else {
                IconButton::new(icons::ARROW_CLOCKWISE, mark("Loop video")).size(btn_sz, 16.0)
            };
            if loop_btn.show_at(ui, loop_r).clicked() {
                self.looping = !self.looping;
                if let Some(pl) = &self.player {
                    pl.set_loop(self.looping);
                }
            }
            rx -= btn_sz + 8.0;

            // Compact volume bar + mute icon button.
            let vol_w = 72.0;
            let vol_r = Rect::from_min_size(pos2(rx - vol_w, row_y + (btn_sz - 20.0) * 0.5), vec2(vol_w, 20.0));
            let vol_resp = ui.interact(vol_r, Id::unique("video-viewer-volume"), Sense::click_and_drag());
            if (vol_resp.is_pointer_button_down_on() || vol_resp.dragged()) && vol_resp.interact_pointer_pos().is_some() {
                let px = vol_resp.interact_pointer_pos().unwrap().x;
                self.volume = ((px - vol_r.left()) / vol_r.width().max(1.0)).clamp(0.0, 1.0);
                if self.volume > 0.01 && self.muted {
                    self.muted = false;
                    if let Some(pl) = &self.player {
                        pl.set_muted(false);
                    }
                }
                if let Some(pl) = &self.player {
                    pl.set_volume(self.volume);
                }
            }
            vol_resp.on_hover_cursor(CursorIcon::PointingHand);
            let vtrack = Rect::from_center_size(vol_r.center(), vec2(vol_r.width(), 4.0));
            ui.painter().rect_filled(vtrack, theme::radius(2.0), theme::white(0.14));
            let shown_vol = if self.muted { 0.0 } else { self.volume };
            ui.painter().rect_filled(Rect::from_min_size(vtrack.min, vec2(vtrack.width() * shown_vol, vtrack.height())), theme::radius(2.0), theme::fg_2());
            ui.painter().circle_filled(pos2(vtrack.left() + vtrack.width() * shown_vol, vtrack.center().y), 5.0, Color32::WHITE);
            rx -= vol_w + 4.0;

            let mute_r = Rect::from_min_size(pos2(rx - btn_sz, row_y), vec2(btn_sz, btn_sz));
            let (vol_icon, vol_lbl) = if self.muted || self.volume < 0.01 {
                (icons::SPEAKER_X, mark("Unmute"))
            } else if self.volume < 0.5 {
                (icons::SPEAKER_LOW, mark("Mute"))
            } else {
                (icons::SPEAKER_HIGH, mark("Mute"))
            };
            if IconButton::new(vol_icon, vol_lbl).size(btn_sz, 16.0).show_at(ui, mute_r).clicked() {
                self.muted = !self.muted;
                if let Some(pl) = &self.player {
                    pl.set_muted(self.muted);
                }
            }
        });
    }

    fn show_inspector(
        &mut self,
        ui: &mut Ui,
        cx: &mut Cx,
        outcome: &mut ViewerOutcome,
        person_picture: &mut dyn FnMut(Option<&str>, &str) -> Option<TextureHandle>,
    ) {
        let ctx = ui.ctx().clone();
        let can_play = self.can_play();

        // Pinned top bar: Rename, Favourite, and Close icon buttons with comfortable 34 px hit targets.
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if IconButton::new(icons::X, mark("Close")).size(34.0, 16.0).show(ui).clicked() {
                    outcome.closed = true;
                }
                let fav_btn = if self.favorite {
                    IconButton::new(icons::STAR, mark("Remove from favourites")).size(34.0, 16.0).backdrop(theme::alpha(theme::WARN, 0.25))
                } else {
                    IconButton::new(icons::STAR, mark("Add to favourites")).size(34.0, 16.0)
                };
                if fav_btn.show(ui).clicked() {
                    self.toggle_favorite(outcome);
                }
                if self.renaming {
                    if IconButton::new(icons::CHECK, mark("Save name")).size(34.0, 16.0).backdrop(theme::alpha(theme::accent(), 0.22)).show(ui).clicked() {
                        self.commit_rename(&ctx);
                    }
                } else if !self.entry.key.starts_with("device:") && IconButton::new(icons::PENCIL_SIMPLE, mark("Rename video")).size(34.0, 16.0).show(ui).clicked() && !self.file_job.running() {
                    self.renaming = true;
                }
            });
        });

        ui.add_space(4.0);

        let show_edit_footer = self.edit_open && can_play;
        let footer_h = if show_edit_footer {
            // (The space, the line and the space over it, then its controls.)
            6.0 + 1.0 + 12.0 + if self.export_job.running() { 12.0 + 32.0 } else { 32.0 }
        } else {
            0.0
        };
        let scroll_h = (ui.available_height() - footer_h).max(80.0);
        // (Between what is scrolled and the footer only the space the footer's height counts.)
        let spacing = std::mem::replace(&mut ui.spacing_mut().item_spacing.y, 0.0);

        // Single scrollable inspector body so long titles, translations, chips, trim/crop, and delete confirm stay reachable at 1040x700.
        egui::ScrollArea::vertical()
            .id_salt("video-viewer-inspector-scroll")
            .max_height(scroll_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = spacing;
                let w = ui.available_width();

                // Full wrapping title row (no premature ellipsis while room exists).
                if self.renaming {
                    let resp = widgets::text_field(ui, "video-rename-input", &mut self.name_draft, tr("Video name"), w, false);
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        self.commit_rename(&ctx);
                    }
                } else {
                    let job = Txt::new(&self.name_draft, 15.5).weight(weight::SEMIBOLD).color(theme::fg()).line_height(21.0).job(w);
                    let galley = ui.painter().layout_job(job);
                    let (tr_rect, tr_resp) = ui.allocate_exact_size(vec2(w, galley.size().y.max(22.0)), Sense::click());
                    ui.painter().galley(tr_rect.min, galley, theme::fg());
                    if tr_resp.double_clicked() && !self.entry.key.starts_with("device:") {
                        self.renaming = true;
                    }
                }

                ui.add_space(4.0);

                // Metadata summary: world name + resolution + duration.
                let mut meta_parts = Vec::new();
                if !self.entry.world_name.trim().is_empty() && self.entry.world_name != self.name_draft {
                    meta_parts.push(self.entry.world_name.clone());
                }
                if self.state.width > 0 && self.state.height > 0 {
                    meta_parts.push(format!("{}×{}", self.state.width, self.state.height));
                }
                if self.state.duration_s > 0.0 {
                    meta_parts.push(format_time(self.state.duration_s));
                }
                if !meta_parts.is_empty() {
                    let line = meta_parts.join(" · ");
                    let job = Txt::new(line, 12.5).color(theme::fg_3()).line_height(17.0).job(w);
                    let galley = ui.painter().layout_job(job);
                    let (mr, _) = ui.allocate_exact_size(vec2(w, galley.size().y.max(18.0)), Sense::hover());
                    ui.painter().galley(mr.min, galley, theme::fg_3());
                }

                if let Some(notice) = &self.state.notice {
                    ui.add_space(6.0);
                    let job = Txt::new(notice.as_str(), 11.5).color(theme::WARN).line_height(16.0).job(w);
                    let galley = ui.painter().layout_job(job);
                    let (nr, _) = ui.allocate_exact_size(vec2(w, galley.size().y.max(16.0)), Sense::hover());
                    ui.painter().galley(nr.min, galley, theme::WARN);
                }

                // People present in the instance at recording time.
                if !self.people.is_empty() {
                    ui.add_space(8.0);
                    let shown_people: Vec<(Option<&str>, &str)> = self.people.iter().take(6).map(|(id, n)| (id.as_deref(), n.as_str())).collect();
                    let extra = self.people.len().saturating_sub(shown_people.len());
                    let people_tex: Vec<Option<TextureHandle>> = shown_people
                        .iter()
                        .enumerate()
                        // (Staged, the first of them has a picture: the video's.)
                        .map(|(i, (id, name))| person_picture(*id, name).or_else(|| self.texture.clone().filter(|_| self.fixture && i == 0)))
                        .collect();
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        for ((_, person), tex) in shown_people.iter().zip(&people_tex) {
                            let chip = Chip::new(person).person(tex.as_ref());
                            let cw = chip.width(ui).min(w);
                            let (cr, _) = ui.allocate_exact_size(vec2(cw, widgets::CHIP_H), Sense::hover());
                            chip.show_at(ui, cr);
                        }
                        if extra > 0 {
                            let more = format!("+{extra}");
                            let chip = Chip::new(&more);
                            let cw = chip.width(ui);
                            let (cr, _) = ui.allocate_exact_size(vec2(cw, widgets::CHIP_H), Sense::hover());
                            chip.show_at(ui, cr);
                        }
                    });
                }

                ui.add_space(10.0);

                // Editable notes field (auto-saves on blur; retains dirty draft on write error).
                let notes_resp = widgets::text_field(ui, "video-notes-input", &mut self.notes_draft, tr("Add a note…"), w, false);
                if notes_resp.lost_focus() {
                    let _ = self.save_notes_if_changed(outcome);
                }

                ui.add_space(12.0);

                // Action buttons (Trim & crop, Save frame, Copy, Show in folder, Open in system player, Delete).
                // Orbiters Share routes are hidden here because Orbiters' API carries pictures and 3D captures only.
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    let edit_variant = if self.edit_open { Variant::Primary } else { Variant::Secondary };
                    if Button::new(tr("Trim & crop")).icon(icons::CROP).variant(edit_variant).size(Size::Sm).enabled(can_play).show(ui).clicked() {
                        self.edit_open = !self.edit_open;
                    }
                    let can_save_frame = can_play && self.last_frame.is_some() && !self.save_frame_job.running();
                    if Button::new(tr("Save frame")).icon(icons::CAMERA).variant(Variant::Secondary).size(Size::Sm).enabled(can_save_frame).show(ui).clicked() {
                        self.save_current_frame(&ctx);
                    }
                    if Button::new(tr("Copy")).icon(icons::COPY).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                        outcome.copy_file = Some(self.path.clone());
                        self.status_note = Some((false, tr("Video copied to clipboard.").into()));
                    }
                    // Set as background (batch 1232): a copy kept as the window's own background, looped and muted.
                    let keeping = super::set_background::busy();
                    if Button::new(tr("Set as background")).icon(icons::IMAGE).variant(Variant::Secondary).size(Size::Sm).enabled(!keeping).show(ui).clicked() && !self.fixture {
                        super::set_background::start(&ctx, self.path.clone());
                    }
                    if Button::new(tr("Show in folder")).icon(icons::FOLDER_OPEN).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                        if !self.fixture {
                            let res = super::editor::files::reveal(&self.path);
                            cx.run(&ctx, res);
                        }
                    }
                    if IconButton::new(icons::ARROW_SQUARE_OUT, mark("Open in system player")).size(34.0, 16.0).show(ui).clicked() {
                        if !self.fixture {
                            let res = crate::controller::open_path(&self.path);
                            cx.run(&ctx, res);
                        }
                    }
                    let del_resp = IconButton::new(icons::TRASH, mark("Delete video")).size(34.0, 16.0).danger().show(ui);
                    if widgets::pressed_fresh(&del_resp) && !self.file_job.running() {
                        self.confirm_delete = !self.confirm_delete;
                    }
                });

                // Two-step inline delete confirmation (fresh press required, Recycle Bin only).
                if self.confirm_delete {
                    ui.add_space(10.0);
                    let frame_fill = theme::alpha(theme::DANGER, 0.14);
                    let frame_stroke = Stroke::new(1.0, theme::alpha(theme::DANGER, 0.35));
                    egui::Frame::NONE
                        .fill(frame_fill)
                        .stroke(frame_stroke)
                        .corner_radius(theme::radius(10.0))
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_min_width((w - 22.0).max(120.0));
                            let job = Txt::new(tr("Delete this video?"), 12.5).weight(weight::MEDIUM).color(theme::fg()).job(ui.available_width());
                            let g = ui.painter().layout_job(job);
                            let (lr, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y.max(18.0)), Sense::hover());
                            ui.painter().galley(lr.min, g, theme::fg());
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if Button::new(tr("Delete")).variant(Variant::Danger).size(Size::Sm).confirm(ui) {
                                    self.confirm_delete = false;
                                    if !self.fixture {
                                        let path = self.path.clone();
                                        self.with_the_file(&ctx, move || FileDone::Deleted(video_rec::delete_video(&path).map_err(|e| format!("{e:#}"))));
                                    } else {
                                        outcome.closed = true;
                                    }
                                }
                                if Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).show(ui).clicked() {
                                    self.confirm_delete = false;
                                }
                            });
                        });
                }

                // Inline Trim & Crop editor section.
                if self.edit_open && can_play {
                    ui.add_space(8.0);
                    widgets::separator(ui);
                    ui.add_space(8.0);
                    self.show_edit_panel(ui, outcome);
                }

                // Status / feedback note at bottom of inspector (wrapping cleanly for long messages).
                if let Some((is_err, msg)) = self.status_note.clone() {
                    ui.add_space(8.0);
                    let tint = if is_err { theme::DANGER } else { theme::OK };
                    let mut shown = egui::Frame::NONE
                        .fill(theme::alpha(tint, 0.14))
                        .stroke(Stroke::new(1.0, theme::alpha(tint, 0.30)))
                        .corner_radius(theme::radius(10.0))
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_min_width((w - 22.0).max(120.0));
                            let job = Txt::new(msg, 12.0).color(theme::fg()).line_height(17.0).job(ui.available_width());
                            let g = ui.painter().layout_job(job);
                            let (nr, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y.max(18.0)), Sense::hover());
                            ui.painter().galley(nr.min, g, theme::fg());
                        })
                        .response
                        .rect;
                    if let Some(copy_path) = self.last_saved_copy.clone() {
                        ui.add_space(6.0);
                        let open = Button::new(tr("Open copy")).icon(icons::PLAY).variant(Variant::Secondary).size(Size::Sm).show(ui);
                        shown = shown.union(open.rect);
                        if open.clicked() {
                            outcome.open_edited = Some(copy_path);
                        }
                    }
                    // What a save says comes under the editor, past the inspector's height: it is brought into view once.
                    if std::mem::take(&mut self.reveal_note) {
                        ui.scroll_to_rect(shown, Some(egui::Align::BOTTOM));
                    }
                }
            });

        // Pinned Save copy / Reset / Cancel footer while editing, so primary actions are never clipped at 1040x700 or in long translations.
        if show_edit_footer {
            ui.add_space(6.0);
            widgets::separator(ui);
            ui.add_space(12.0);
            self.show_edit_footer(ui, cx.snap.settings.video.quality);
        }
    }

    fn show_edit_panel(&mut self, ui: &mut Ui, _outcome: &mut ViewerOutcome) {
        let w = ui.available_width();
        let dur = self.state.duration_s.max(0.1);
        let min_span = 0.04_f64.min(dur * 0.5);
        self.trim_start_s = self.trim_start_s.clamp(0.0, (dur - min_span).max(0.0));
        self.trim_end_s = self.trim_end_s.clamp((self.trim_start_s + min_span).min(dur), dur);

        // Trim header + exact sub-second endpoints + clear Set start / Set end buttons at playhead.
        let (tr_h, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
        widgets::text(ui.painter(), pos2(tr_h.left(), tr_h.center().y), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(tr("Trim")), 13.0).weight(weight::SEMIBOLD).color(theme::fg()));

        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            if Button::new(tr("Set start")).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                self.trim_start_s = self.state.position_s.clamp(0.0, (self.trim_end_s - min_span).max(0.0));
            }
            if Button::new(tr("Set end")).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                self.trim_end_s = self.state.position_s.clamp((self.trim_start_s + min_span).min(dur), dur);
            }
        });

        ui.add_space(10.0);
        let (cr, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
        widgets::text(ui.painter(), pos2(cr.left(), cr.center().y), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(tr("Crop & framing")), 13.0).weight(weight::SEMIBOLD).color(theme::fg()));
        ui.add_space(5.0);

        // Original + Social media group (matching camera framing picker grouping).
        let (sh, _) = ui.allocate_exact_size(vec2(w, 16.0), Sense::hover());
        widgets::text(ui.painter(), pos2(sh.left(), sh.center().y), Align2::LEFT_CENTER, &Txt::new(tr("Social media"), 11.5).weight(weight::MEDIUM).color(theme::fg_3()));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
            for g in std::iter::once(FramingGuide::None).chain(FramingGuide::SOCIAL) {
                let lbl = g.ratio_label().unwrap_or_else(|| tr("Original"));
                let chip = Chip::new(lbl).selected(self.guide == g);
                let cw = chip.width(ui);
                let (r, _) = ui.allocate_exact_size(vec2(cw, widgets::CHIP_H), Sense::hover());
                if chip.show_at(ui, r).response.clicked() {
                    self.guide = g;
                }
            }
        });

        ui.add_space(6.0);
        let (fh, _) = ui.allocate_exact_size(vec2(w, 16.0), Sense::hover());
        widgets::text(ui.painter(), pos2(fh.left(), fh.center().y), Align2::LEFT_CENTER, &Txt::new(tr("Broadcast and film"), 11.5).weight(weight::MEDIUM).color(theme::fg_3()));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
            for g in FramingGuide::FILM {
                let lbl = g.ratio_label().unwrap_or("");
                let chip = Chip::new(lbl).selected(self.guide == g);
                let cw = chip.width(ui);
                let (r, _) = ui.allocate_exact_size(vec2(cw, widgets::CHIP_H), Sense::hover());
                if chip.show_at(ui, r).response.clicked() {
                    self.guide = g;
                }
            }
        });

        ui.add_space(8.0);

        let has_crop = compute_edit_crop(self.state.width.max(16), self.state.height.max(16), self.guide, None).is_some();
        let mode_hint = if has_crop {
            tr("Saves a new cropped video and keeps the original. Re-encoding may slightly reduce quality.")
        } else if !orbiters_video::can_stream_copy() {
            // No lossless cut here (a Mac): a trim is encoded again too, and says so.
            tr("Saves a new trimmed video and keeps the original. Re-encoding may slightly reduce quality.")
        } else {
            tr("Saves a new trimmed video and keeps the original. Streams are copied directly for fast, lossless saving.")
        };
        let hint_job = Txt::new(mode_hint, 11.5).color(theme::fg_3()).line_height(16.0).job(w);
        let hint_g = ui.painter().layout_job(hint_job);
        let (hr, _) = ui.allocate_exact_size(vec2(w, hint_g.size().y.max(18.0)), Sense::hover());
        ui.painter().galley(hr.min, hint_g, theme::fg_3());
    }

    fn show_edit_footer(&mut self, ui: &mut Ui, quality: VideoQuality) {
        let ctx = ui.ctx().clone();
        let w = ui.available_width();
        let dur = self.state.duration_s.max(0.1);
        let has_crop = compute_edit_crop(self.state.width.max(16), self.state.height.max(16), self.guide, None).is_some();
        let has_trim = self.trim_start_s > 0.01 || self.trim_end_s + 0.01 < dur;
        let can_export = (has_crop || has_trim) && !self.export_job.running();

        if self.export_job.running() {
            let frac = (self.export_progress.load(Ordering::Relaxed) as f32 / 1000.0).clamp(0.0, 1.0);
            widgets::progress(ui, Id::unique("video-export-progress"), frac, 6.0);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let text = tr!("Saving copy… {percent}%", percent = (frac * 100.0).round() as u32);
                let tw = (w - 84.0).max(80.0);
                let (pr, _) = ui.allocate_exact_size(vec2(tw, 28.0), Sense::hover());
                widgets::text_truncated(ui.painter(), pos2(pr.left(), pr.center().y), Align2::LEFT_CENTER, &Txt::new(text, 12.0).color(theme::fg_2()), tw);
                if Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).show(ui).clicked() {
                    if let Some(flag) = &self.export_cancel {
                        flag.store(true, Ordering::Release);
                    }
                }
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                if Button::new(tr("Save copy")).icon(icons::FLOPPY_DISK).variant(Variant::Primary).size(Size::Sm).enabled(can_export).show(ui).clicked() {
                    self.start_export(&ctx, quality);
                }
                if (has_trim || self.guide != FramingGuide::None)
                    && Button::new(tr("Reset")).variant(Variant::Ghost).size(Size::Sm).show(ui).clicked()
                {
                    self.trim_start_s = 0.0;
                    self.trim_end_s = dur;
                    self.guide = FramingGuide::None;
                }
            });
        }
    }
}

/// Corners of the picture in the window.
const PICTURE_RADIUS: f32 = 14.0;
const PAD: f32 = 20.0;
/// Between the picture and the controls under it, and between them and the details.
const GAP: f32 = 14.0;
/// The controls under the picture: a line and a row of buttons.
const BAR: f32 = 26.0 + 8.0 + 34.0;
const BAR_EDITING: f32 = timeline::HEIGHT + 10.0 + 34.0;

/// Where the parts of the open window go.
#[derive(Clone, Copy, Debug)]
struct Layout {
    window: Rect,
    picture: Rect,
    bar: Rect,
    side: Rect,
}

/// The window in `area` for a video `size` large: the picture whole and in its own shape, as large as fits (a tiny one no more than two and a
/// half times its size), the window no larger than that asks, its controls and its details having the room they need.
fn layout(area: Rect, size: egui::Vec2, editing: bool) -> Layout {
    let size = if size.x >= 1.0 && size.y >= 1.0 { size } else { vec2(1920.0, 1080.0) };
    let bar_h = if editing { BAR_EDITING } else { BAR };
    let side_w = (area.width() * 0.33).clamp(300.0, 372.0);
    let room = vec2((area.width() - side_w - 3.0 * PAD).max(120.0), (area.height() - 2.0 * PAD - GAP - bar_h).max(120.0)).min(vec2(1280.0, 1000.0));
    let k = (room.x / size.x).min(room.y / size.y).min(2.5);
    let picture = size * k;
    let column = picture.x.max(440.0f32.min(room.x));
    let least = if editing { 580.0f32 } else { 480.0 };
    let h = (picture.y + 2.0 * PAD + GAP + bar_h).max(least.min(area.height()));
    let window = Rect::from_center_size(area.center(), vec2(column + side_w + 3.0 * PAD, h));
    let left = Rect::from_min_size(window.min + vec2(PAD, PAD), vec2(column, h - 2.0 * PAD));
    let bar = Rect::from_min_max(pos2(left.left(), left.bottom() - bar_h), left.max);
    let stage = Rect::from_min_max(left.min, pos2(left.right(), bar.top() - GAP));
    let side = Rect::from_min_max(pos2(left.right() + PAD, left.top()), window.max - vec2(PAD, PAD));
    Layout { window, picture: Rect::from_center_size(stage.center(), picture), bar, side }
}

/// Corners of the card's picture it opened from.
fn morph_radius(origin: Option<(Rect, f32)>) -> f32 {
    origin.map_or(PICTURE_RADIUS, |(_, r)| r)
}

/// Nothing of the video to show yet.
fn own_is_missing(poster: &Option<TextureHandle>, before: &Option<TextureHandle>) -> bool {
    poster.is_none() && before.is_none()
}

fn paint_crop_guide(painter: &egui::Painter, frame_rect: Rect, src_w: u32, src_h: u32, guide: FramingGuide) {
    let crop = guide.pixel_crop(src_w, src_h);
    let fx0 = crop.x as f32 / src_w as f32;
    let fy0 = crop.y as f32 / src_h as f32;
    let fx1 = (crop.x + crop.width) as f32 / src_w as f32;
    let fy1 = (crop.y + crop.height) as f32 / src_h as f32;
    let inner = Rect::from_min_max(
        pos2(frame_rect.left() + frame_rect.width() * fx0, frame_rect.top() + frame_rect.height() * fy0),
        pos2(frame_rect.left() + frame_rect.width() * fx1, frame_rect.top() + frame_rect.height() * fy1),
    );
    let dim = Color32::from_black_alpha(150);
    // (Inside the picture's round corners.)
    let shape = paint::squircle_points(frame_rect, theme::squircle(PICTURE_RADIUS));
    if inner.top() > frame_rect.top() {
        timeline::within(painter, Rect::from_min_max(frame_rect.min, pos2(frame_rect.right(), inner.top())), &shape, dim);
    }
    if inner.bottom() < frame_rect.bottom() {
        timeline::within(painter, Rect::from_min_max(pos2(frame_rect.left(), inner.bottom()), frame_rect.max), &shape, dim);
    }
    if inner.left() > frame_rect.left() {
        timeline::within(painter, Rect::from_min_max(pos2(frame_rect.left(), inner.top()), pos2(inner.left(), inner.bottom())), &shape, dim);
    }
    if inner.right() < frame_rect.right() {
        timeline::within(painter, Rect::from_min_max(pos2(inner.right(), inner.top()), pos2(frame_rect.right(), inner.bottom())), &shape, dim);
    }
    let line = Stroke::new(1.5, theme::accent());
    if inner.width() > frame_rect.width() - 1.0 && inner.height() > frame_rect.height() - 1.0 {
        // All of it is kept: along the picture's own corners.
        paint::stroke_squircle(painter, inner.shrink(0.75), theme::squircle(PICTURE_RADIUS), line);
    } else {
        painter.rect_stroke(inner, 0.0, line, StrokeKind::Inside);
    }
    if let Some(lbl) = guide.ratio_label() {
        widgets::text(
            painter,
            pos2(inner.left() + 8.0, inner.top() + 8.0),
            Align2::LEFT_TOP,
            &Txt::new(lbl, 11.5).weight(weight::SEMIBOLD).color(Color32::WHITE),
        );
    }
}

/// The trim start once the frame shown for the start handle's seek (`pending`) arrives: that frame's own time. Paused
/// between two frames, a seek shows the earlier one, while a saved copy starts at the first frame at or after its start: the
/// start is moved to the frame shown so both are the same frame. `None` for a frame of an earlier seek.
fn snapped_start(pending: Option<u64>, frame: &DecodedFrame, end_s: f64) -> Option<f64> {
    let tag = pending?;
    (frame.seek >= tag && frame.pts_s < end_s).then(|| frame.pts_s.max(0.0))
}

pub fn format_time(seconds: f64) -> String {
    let total = seconds.max(0.0).round() as u64;
    let mins = total / 60;
    let secs = total % 60;
    format!("{mins}:{secs:02}")
}

/// Formats seconds with hundredth-of-a-second precision (`0:02.50`) so frame steps within a single second
/// always display distinct timestamps.
pub fn format_precise_time(seconds: f64) -> String {
    let cs = (seconds.max(0.0) * 100.0).round() as u64;
    let total_s = cs / 100;
    let frac = cs % 100;
    let mins = total_s / 60;
    let secs = total_s % 60;
    format!("{mins}:{secs:02}.{frac:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, LayerId, Modifiers, Pos2, RawInput, Vec2};

    fn sample_entry() -> Entry {
        Entry {
            key: "C:/Videos/2026-12-09 Twilight Observatory Very Long Recording Name.mp4".into(),
            world_id: "wrld_test".into(),
            world_name: "Twilight Observatory".into(),
            taken: 1_700_000_000,
            instance: Some("12345".into()),
            source_key: None,
            people: vec!["Robin".into(), "Kim".into(), "Sam".into()],
            local: Some(Local::Video {
                path: PathBuf::from("C:/Videos/2026-12-09 Twilight Observatory Very Long Recording Name.mp4"),
                duration_s: 24.0,
                notes: "Sunset view from the balcony".into(),
                favorite: true,
            }),
            remote: None,
            content: Default::default(),
            ready: true,
            no_keyframes: false,
            picture_mode: None,
            no_depth: false,
            trimmed: false,
            result: None,
            improved: false,
            picture: None,
            size: Some([1920, 1080]),
            layers: Vec::new(),
            edits: None,
            uploaded_edits: None,
        }
    }

    /// Waits (at most ten seconds) for `done`, reading what the player says as the page does each frame.
    fn wait_for(viewer: &mut VideoViewer, ctx: &egui::Context, what: &str, done: impl Fn(&VideoViewer) -> bool) {
        let until = std::time::Instant::now() + Duration::from_secs(10);
        let mut outcome = ViewerOutcome::default();
        loop {
            viewer.poll(ctx, &mut outcome);
            if done(viewer) {
                return;
            }
            assert!(std::time::Instant::now() < until, "{what}: {:?} {:?}", viewer.state, viewer.status_note);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// A real video (where videos play: Windows and a Mac) opens in the viewer, shows its first frame, seeks, steps a frame each way, and saves a
    /// trimmed, cropped copy that opens in turn. A Mac encodes every copy again: its note never says lossless. No sound (`open_silent`).
    #[test]
    fn a_real_video_plays_seeks_steps_and_saves_a_trimmed_cropped_copy() {
        if !orbiters_video::can_play() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("orbiters-viewer-real-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let video = dir.join("2026-12-12 21-40 Dusk Hills.mp4");
        std::fs::copy(crate::controller::video_rec::listing_tests::fixture(), &video).unwrap();
        let entry_for = |path: &std::path::Path| {
            let mut e = sample_entry();
            e.key = path.to_string_lossy().into();
            e.local = Some(Local::Video { path: path.to_path_buf(), duration_s: 0.0, notes: String::new(), favorite: false });
            e
        };
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        // With Trim & crop open: paused on its first frame.
        let mut viewer = VideoViewer::open_silent(&ctx, entry_for(&video), true);
        assert!(viewer.player_error.is_none(), "{:?}", viewer.player_error);
        assert!(viewer.edit_open);
        wait_for(&mut viewer, &ctx, "the first frame", |v| v.last_frame.is_some() && !v.state.loading);
        assert!((viewer.state.duration_s - 2.0).abs() < 0.1, "{:?}", viewer.state);
        assert_eq!((viewer.state.width, viewer.state.height), (320, 180));
        assert!(!viewer.state.playing, "Trim & crop opens paused");

        let frame = 1.0 / 30.0;
        viewer.player.as_ref().unwrap().seek(1.0);
        wait_for(&mut viewer, &ctx, "the seek", |v| (v.state.position_s - 1.0).abs() < 0.02);
        viewer.player.as_ref().unwrap().step_frame(1);
        wait_for(&mut viewer, &ctx, "a frame on", |v| (v.state.position_s - (1.0 + frame)).abs() < 0.01);
        viewer.player.as_ref().unwrap().step_frame(-1);
        wait_for(&mut viewer, &ctx, "a frame back", |v| (v.state.position_s - 1.0).abs() < 0.01);

        (viewer.trim_start_s, viewer.trim_end_s, viewer.guide) = (0.5, 1.5, FramingGuide::Ratio1x1);
        viewer.start_export(&ctx, VideoQuality::default());
        let until = std::time::Instant::now() + Duration::from_secs(60);
        while viewer.exporting() || viewer.status_note.is_none() {
            assert!(std::time::Instant::now() < until, "the copy was not saved in a minute");
            viewer.poll(&ctx, &mut ViewerOutcome::default());
            std::thread::sleep(Duration::from_millis(20));
        }
        let note = viewer.status_note.clone().unwrap();
        assert!(!note.0, "saved: {note:?}");
        if !orbiters_video::can_stream_copy() {
            assert_eq!(note.1, tr("Saved edited video copy."), "never lossless where every copy is encoded again");
        }
        let copy = viewer.last_saved_copy.clone().expect("the copy");
        assert!(copy.is_file() && copy.parent() == Some(dir.as_path()), "beside the original: {copy:?}");
        let info = orbiters_video::probe_mp4(&copy).unwrap();
        assert!((info.duration_s - 1.0).abs() < 0.1, "trimmed to a second: {info:?}");
        assert_eq!(info.width, info.height, "cropped square: {info:?}");
        assert!(video.is_file(), "the original kept");

        let mut opened = VideoViewer::open_silent(&ctx, entry_for(&copy), false);
        wait_for(&mut opened, &ctx, "the copy's first frame", |v| v.last_frame.is_some() && !v.state.loading);
        assert_eq!(opened.state.width, opened.state.height);
        drop((viewer, opened));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Whatever the video's shape and the room there is, the window is in it, the picture whole, in its own shape and as large as fits beside
    /// what the window needs: it touches the window's padding one way or the other, or is as large as a small video gets.
    #[test]
    fn the_window_takes_the_videos_own_shape() {
        for room in [vec2(904.0, 624.0), vec2(1304.0, 824.0), vec2(2400.0, 1300.0)] {
            for size in [vec2(1920.0, 1080.0), vec2(1080.0, 1920.0), vec2(2560.0, 720.0), vec2(1000.0, 1000.0), vec2(160.0, 120.0), vec2(3840.0, 400.0)] {
                for editing in [false, true] {
                    let area = Rect::from_min_size(pos2(68.0, 52.0), room);
                    let l = layout(area, size, editing);
                    let what = format!("{size:?} in {room:?}, editing {editing}: {l:?}");
                    assert!(area.expand(0.01).contains_rect(l.window), "{what}");
                    let inside = l.window.shrink(PAD - 0.01);
                    assert!([l.picture, l.bar, l.side].iter().all(|r| inside.contains_rect(*r) && r.is_positive()), "{what}");
                    assert!(l.picture.bottom() <= l.bar.top() - GAP + 0.01 && l.picture.right() <= l.side.left() - PAD + 0.01 && l.bar.width() >= 430.0, "{what}");
                    assert!((l.picture.width() / l.picture.height() - size.x / size.y).abs() < 0.01, "{what}");
                    let (across, down) = (l.side.left() - PAD - inside.left() - l.picture.width(), l.bar.top() - GAP - inside.top() - l.picture.height());
                    assert!(across < 1.0 || down < 1.0 || l.picture.width() >= 2.49 * size.x, "smaller than it could be: {what}");
                }
            }
        }
    }

    /// A new name is given off the window's thread, once the player let go of the file; it plays on from where it was. Leaving meanwhile
    /// waits for it, so what came of it is not lost.
    #[test]
    fn a_new_name_is_given_off_the_windows_thread_and_leaving_waits_for_it() {
        if !orbiters_video::can_play() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("orbiters-viewer-rename-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let video = dir.join("Dusk Hills.mp4");
        std::fs::copy(crate::controller::video_rec::listing_tests::fixture(), &video).unwrap();
        let mut entry = sample_entry();
        entry.key = video.to_string_lossy().into();
        entry.local = Some(Local::Video { path: video.clone(), duration_s: 0.0, notes: String::new(), favorite: false });
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let mut viewer = VideoViewer::open_silent(&ctx, entry, true);
        wait_for(&mut viewer, &ctx, "the first frame", |v| v.last_frame.is_some() && !v.state.loading);
        viewer.player.as_ref().unwrap().seek(1.0);
        wait_for(&mut viewer, &ctx, "the seek", |v| (v.state.position_s - 1.0).abs() < 0.02);

        viewer.name_draft = "Dawn Hills".into();
        viewer.commit_rename(&ctx);
        assert!(viewer.file_job.running() && viewer.player.is_none() && viewer.path == video, "the window goes on meanwhile");
        wait_for(&mut viewer, &ctx, "the new name", |v| !v.file_job.running());
        let renamed = dir.join("Dawn Hills.mp4");
        assert!(viewer.path == renamed && renamed.is_file() && !video.exists(), "{:?}", viewer.status_note);
        wait_for(&mut viewer, &ctx, "the same place", |v| v.player.is_some() && (v.state.position_s - 1.0).abs() < 0.02);

        viewer.name_draft = "Night Hills".into();
        viewer.commit_rename(&ctx);
        let mut outcome = ViewerOutcome { closed: true, ..Default::default() };
        viewer.settle_notes_before_leaving(&mut outcome);
        assert!(!outcome.closed, "left only once its file has its name");
        let until = std::time::Instant::now() + Duration::from_secs(20);
        while !outcome.closed {
            assert!(std::time::Instant::now() < until, "never left: {:?}", viewer.status_note);
            viewer.poll(&ctx, &mut outcome);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(outcome.changed && dir.join("Night Hills.mp4").is_file(), "{:?}", viewer.status_note);
        drop(viewer);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn format_precise_time_distinguishes_frames_within_one_second() {
        assert_eq!(format_precise_time(2.5), "0:02.50");
        assert_eq!(format_precise_time(2.533), "0:02.53");
        assert_ne!(format_precise_time(2.50), format_precise_time(2.533));
        assert_eq!(format_precise_time(65.08), "1:05.08");
    }

    #[test]
    fn shortcuts_do_not_fire_while_renaming_or_with_nothing_to_play() {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        for (state, arrow) in [("renaming", Key::ArrowRight), ("no player", Key::ArrowLeft)] {
            let mut viewer = VideoViewer::staged(&ctx, sample_entry(), false, FramingGuide::None);
            if state == "renaming" {
                viewer.renaming = true;
            } else {
                viewer.fixture = false;
                viewer.player = None;
                viewer.player_error = Some("Not available here".into());
            }
            let events = [Key::Space, Key::M, Key::L, Key::F, arrow]
                .map(|key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE })
                .to_vec();
            let mut outcome = ViewerOutcome::default();
            let mut out = ctx.run_ui(RawInput { events, ..Default::default() }, |ui| {
                viewer.handle_shortcuts(ui.ctx(), &mut outcome);
            });
            out.textures_delta.clear();
            assert!(!viewer.state.playing, "{state}: Space must not toggle play");
            assert!(!viewer.muted, "{state}: M must not mute");
            assert!(!viewer.looping, "{state}: L must not toggle loop");
            assert!(viewer.full.is_none(), "{state}: F must not toggle fullscreen");
            assert!((viewer.state.position_s - 8.4).abs() < 1e-6, "{state}: {arrow:?} must not seek");
        }
    }

    /// The page behind the viewer never reads through its card. Where frames are transparent (as the window was always drawn) or plain, in
    /// Optimized mode, and wherever nothing can be blurred (no GPU), the card hides it; of glass, or translucent, it lets the page through
    /// blurred, never sharp.
    #[test]
    fn the_viewer_card_hides_the_page_behind_it() {
        use orbiters_ui::looks::{self, Fill, Looks};
        // Drawn on a thread with room to spare: the frame is deep, and a failed check must unwind cleanly here.
        let drawn = std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
            for frames in [Fill::Transparent, Fill::Plain, Fill::Translucent, Fill::Glass] {
                for optimized in [false, true] {
                    looks::with(Looks { frames, ..Looks::ORBITERS }, || {
                        orbiters_ui::with_optimized(optimized, || {
                            let shines = !optimized && matches!(frames, Fill::Translucent | Fill::Glass);
                            the_card_over_stripes(None, false, &format!("{frames:?}, optimized {optimized}, no GPU"));
                            match orbiters_ui::offscreen::Offscreen::new() {
                                Ok(gpu) => the_card_over_stripes(Some(gpu), shines, &format!("{frames:?}, optimized {optimized}")),
                                Err(e) => eprintln!("no GPU: only half of it checked ({e})"),
                            }
                        });
                    });
                }
            }
        });
        if let Err(e) = drawn.unwrap().join() {
            std::panic::resume_unwind(e);
        }
    }

    /// The viewer over a page of fine stripes, red on black, then blue; `shines`: the page is to be seen in the card, blurred.
    fn the_card_over_stripes(mut gpu: Option<orbiters_ui::offscreen::Offscreen>, shines: bool, what: &str) {
        const SIZE: Vec2 = vec2(1040.0, 700.0);
        // A free piece of the card's right side, under what the viewer says of the video.
        let free = Rect::from_min_max(pos2(700.0, 530.0), pos2(930.0, 580.0));
        let ctl: crate::backend::Ctl = std::sync::Arc::new(crate::backend::Local::new(crate::controller::Controller::new(orbiters_core::settings::Settings::default())));
        let snap = (*ctl.view()).clone();
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        if let Some(gpu) = &gpu {
            orbiters_ui::surface::set_textures(&ctx, gpu.textures());
        }
        let mut viewer = VideoViewer::staged(&ctx, sample_entry(), false, FramingGuide::None);
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let mut shapes = Vec::new();
        let mut pictures = Vec::new();
        // Each time once it has faded in and what is behind it was taken up. (Two hues: what comes through is held under one brightness.)
        for i in 0..24 {
            let light = if i < 12 { Color32::RED } else { Color32::BLUE };
            let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), time: Some(i as f64 * 0.5), ..Default::default() };
            let mut draw = |ui: &mut Ui| {
                let page = LayerId::background();
                let p = ui.ctx().layer_painter(page);
                p.rect_filled(Rect::from_min_size(Pos2::ZERO, SIZE), 0.0, Color32::BLACK);
                for x in (0..SIZE.x as i32).step_by(4) {
                    p.rect_filled(Rect::from_min_size(pos2(x as f32, 0.0), vec2(2.0, SIZE.y)), 0.0, light);
                }
                let mut cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
                let _ = viewer.show(ui, &mut cx, &mut |_, _| None);
            };
            match &mut gpu {
                Some(gpu) => {
                    let picture = gpu.frame(&ctx, input, &mut draw, i % 12 == 11).expect("a frame");
                    pictures.extend(picture);
                }
                None => {
                    let mut out = ctx.run_ui(input, &mut draw);
                    out.textures_delta.clear();
                    shapes = out.shapes;
                }
            }
        }
        if gpu.is_none() {
            // Without a GPU there is no picture: what is drawn over the page there must hide it by itself.
            let hidden = |p: Pos2| shapes.iter().any(|c| c.clip_rect.contains(p) && hides(&c.shape, p, Rect::from_min_size(Pos2::ZERO, SIZE)));
            for p in [free.left_top(), free.center(), free.right_bottom(), pos2(520.0, 134.0), pos2(740.0, 134.0)] {
                assert!(hidden(p), "{what}: the page shows at {p:?}");
            }
            return;
        }
        let at = |k: usize, x: i32, y: i32| pictures[k].pixels[x as usize + y as usize * SIZE.x as usize];
        let apart = |a: Color32, b: Color32| (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0);
        let all = || (free.top() as i32..free.bottom() as i32).step_by(5).flat_map(|y| (free.left() as i32..free.right() as i32).map(move |x| (x, y)));
        // The stripes are 2 wide: seen sharp, what is 2 away from a red one is black.
        let sharp = all().map(|(x, y)| apart(at(0, x, y), at(0, x + 2, y))).max().unwrap_or(0);
        assert!(sharp <= 4, "{what}: the page is seen sharp in the card, {sharp} of 255");
        let through = all().map(|(x, y)| apart(at(0, x, y), at(1, x, y))).max().unwrap_or(0);
        if shines {
            assert!(through >= 20, "{what}: nothing of the page is seen in the card, {through} of 255");
        } else {
            assert_eq!(through, 0, "{what}: the page shows in the card");
        }
    }

    /// Whether `shape` hides all that is behind it at `p` (the page's own shapes, as large as the `window`, are what is to be hidden).
    fn hides(shape: &egui::Shape, p: Pos2, window: Rect) -> bool {
        match shape {
            egui::Shape::Vec(all) => all.iter().any(|s| hides(s, p, window)),
            _ if shape.visual_bounding_rect().height() >= window.height() => false,
            // (All of it but the squares its corners are cut out of.)
            egui::Shape::Rect(r) => {
                let corner = r.corner_radius.average();
                r.fill.a() == 255 && (r.rect.shrink2(vec2(corner, 0.0)).contains(p) || r.rect.shrink2(vec2(0.0, corner)).contains(p))
            }
            egui::Shape::Mesh(m) => m.indices.chunks_exact(3).any(|t| {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| m.vertices[i as usize]);
                let side = |a: Pos2, b: Pos2| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
                let sides = [side(a.pos, b.pos), side(b.pos, c.pos), side(c.pos, a.pos)];
                [a, b, c].iter().all(|v| v.color.a() == 255) && (sides.iter().all(|s| *s >= 0.0) || sides.iter().all(|s| *s <= 0.0))
            }),
            _ => false,
        }
    }

    /// REC-01: a note whose save fails is never lost by closing. The viewer stays open with the draft and says that
    /// closing again discards it; only that second close leaves. Stepping to a neighbour is held back the same way.
    #[test]
    fn an_unsaved_note_keeps_the_viewer_open_until_saved_or_discarded() {
        let ctx = egui::Context::default();
        let mut viewer = VideoViewer::staged(&ctx, sample_entry(), false, FramingGuide::None);
        viewer.notes_draft = "A new note".into();
        let mut failing = |_: &Path, _: &str| -> anyhow::Result<()> { anyhow::bail!("disk is read-only") };

        let mut out = ViewerOutcome { step: Some(1), ..Default::default() };
        viewer.settle_notes_with(&mut out, &mut failing);
        assert!(out.step.is_none(), "stepping away with an unsaved note is held back");
        assert_eq!(viewer.notes_draft, "A new note");

        let mut out = ViewerOutcome { closed: true, ..Default::default() };
        viewer.settle_notes_with(&mut out, &mut failing);
        assert!(out.closed, "the second leave with the same draft discards it, as the message said");

        viewer.notes_draft = "Another note".into();
        let mut out = ViewerOutcome { closed: true, ..Default::default() };
        viewer.settle_notes_with(&mut out, &mut failing);
        assert!(!out.closed, "a changed draft is held again");
        let (is_err, msg) = viewer.status_note.clone().unwrap();
        assert!(is_err && msg.contains("disk is read-only") && msg.contains("close again"), "{msg}");

        let mut saved = Vec::new();
        let mut ok = |_: &Path, n: &str| -> anyhow::Result<()> {
            saved.push(n.to_string());
            Ok(())
        };
        let mut out = ViewerOutcome { closed: true, ..Default::default() };
        viewer.settle_notes_with(&mut out, &mut ok);
        assert!(out.closed && out.changed);
        assert_eq!(saved, vec!["Another note".to_string()]);
    }

    /// REC-09: dragging the start handle between two frames showed the earlier frame, while the saved copy began with the
    /// next one (a start at 1.125 s showed 1.000 s and saved from 1.250 s). The start becomes the shown frame's own time, and
    /// only for the frame of the latest seek.
    #[test]
    fn the_trim_start_is_the_frame_shown_for_the_latest_seek() {
        let frame = |seek, pts_s| DecodedFrame { serial: 1, seek, pts_s, width: 2, height: 2, rgba: vec![0; 16] };
        assert_eq!(snapped_start(Some(3), &frame(3, 1.0), 10.0), Some(1.0), "the frame shown for 1.125 s is the one at 1.000 s");
        assert_eq!(snapped_start(Some(3), &frame(2, 0.5), 10.0), None, "a frame of an earlier drag position");
        assert_eq!(snapped_start(Some(3), &frame(4, 1.5), 10.0), Some(1.5));
        assert_eq!(snapped_start(None, &frame(3, 1.0), 10.0), None, "no drag: the start stays");
        assert_eq!(snapped_start(Some(3), &frame(3, 10.0), 10.0), None, "never at or past the end");
    }
}
