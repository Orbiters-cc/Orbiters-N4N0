//! In-app video viewer and editor for "Photos & captures".
//!
//! Opens recorded `.mp4` videos in Orbiters' own lightbox instead of handing off to the system player:
//! - Off-thread Media Foundation playback (`orbiters_video::player::VideoPlayer`) with audio routed through
//!   Orbiters' own `orbiters_sound::PcmStream` (WASAPI default-device-following output, zero GPL codecs).
//! - Play/pause (`Space`), seek bar, frame stepping (`,` / `.`), ±5 s seek (`←`/`→`), volume/mute (`M`), loop (`L`),
//!   and fullscreen (`F` / `Esc`).
//! - Metadata & management: inline rename, favourite star, world/date/instance people, notes, copy file, show in
//!   folder, open in system player, and delete (to Trash, with confirmation).
//! - Inline Edit (Trim & Crop): start/end trim range (lossless keyframe stream copy when no crop is active),
//!   framing-guide crop presets drawn live over the video (GPU re-encode via `orbiters_video::edit`), and
//!   "Save frame" to save the current frame as a VRChat-tagged PNG in VRChat's pictures folder.

use super::{Cx, Job};
use crate::controller::shares::{Entry, Local};
use crate::controller::video_rec;
use egui::{pos2, vec2, Align2, Color32, ColorImage, CursorIcon, Id, Key, Order, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, UiBuilder};
use orbiters_core::video::{FramingGuide, VideoQuality};
use orbiters_i18n::{mark, tr};
use orbiters_ui::{
    icons,
    theme::{self, weight, Txt},
    widgets::{self, Button, Chip, IconButton, Size, Variant},
};
use orbiters_video::edit::{compute_edit_crop, export_edited_video, VideoEditOptions, VideoEditResult};
use orbiters_video::player::{AudioSink, DecodedFrame, PlayerState, VideoPlayer};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicU32, Ordering},
    Arc,
};

/// Bridges `orbiters_video::player::AudioSink` onto Orbiters' own `orbiters_sound::PcmStream` output path.
struct SoundAudioSink(orbiters_sound::PcmStream);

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
    fullscreen: bool,
    /// Metadata & inline editing fields.
    name_draft: String,
    renaming: bool,
    notes_draft: String,
    notes_saved: String,
    favorite: bool,
    people: Vec<String>,
    people_job: Job<Vec<String>>,
    /// Delete two-step confirmation.
    confirm_delete: bool,
    /// Trim & crop panel state.
    edit_open: bool,
    trim_start_s: f64,
    trim_end_s: f64,
    guide: FramingGuide,
    export_job: Job<Result<VideoEditResult, String>>,
    export_progress: Arc<AtomicU32>,
    last_saved_copy: Option<PathBuf>,
    /// Inline status/feedback banner inside the viewer.
    status_note: Option<(bool, String)>,
    fixture: bool,
}

impl VideoViewer {
    /// Opens a real `.mp4` video for playback (and optionally opens the Trim & Crop drawer immediately).
    pub fn open(ctx: &egui::Context, entry: Entry, edit_open: bool) -> Self {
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
        let people = if !entry.people.is_empty() {
            entry.people.clone()
        } else {
            meta.as_ref().map(|m| m.people.clone()).unwrap_or_default()
        };
        let name_draft = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();

        // Spawn async lookup of who was in the instance if we didn't have cached people.
        let people_job = if people.is_empty() && !entry.world_id.is_empty() && entry.taken > 0 {
            let wid = entry.world_id.clone();
            let inst = entry.instance.clone();
            let taken = entry.taken;
            Job::spawn(ctx, move || {
                let logs = if cfg!(test) { None } else { orbiters_core::paths::vrchat_log_dir() };
                orbiters_core::visited::who_was_there(None, &wid, inst.as_deref(), taken, logs.as_deref())
                    .into_iter()
                    .map(|p| p.name)
                    .collect()
            })
        } else {
            Job::default()
        };

        let mut viewer = Self {
            entry,
            path: path.clone(),
            neighbours: (false, false),
            player: None,
            player_error: None,
            texture: None,
            last_serial: 0,
            last_frame: None,
            state: PlayerState { duration_s, ..Default::default() },
            volume: 1.0,
            muted: false,
            looping: false,
            fullscreen: false,
            name_draft,
            renaming: false,
            notes_draft: notes.clone(),
            notes_saved: notes,
            favorite,
            people,
            people_job,
            confirm_delete: false,
            edit_open,
            trim_start_s: 0.0,
            trim_end_s: duration_s,
            guide: FramingGuide::None,
            export_job: Job::default(),
            export_progress: Arc::new(AtomicU32::new(0)),
            last_saved_copy: None,
            status_note: None,
            fixture: false,
        };
        viewer.start_player(ctx, !edit_open);
        viewer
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
        let duration_s = entry.video_duration_s().unwrap_or(24.0).max(1.0);
        let name_draft = path.file_stem().and_then(|s| s.to_str()).unwrap_or("video").to_string(); // i18n: not shown (fallback stem in screenshot fixture)
        let notes = entry.video_notes().to_string();
        Self {
            people: entry.people.clone(),
            favorite: entry.video_favorite(),
            entry,
            path,
            neighbours: (true, true),
            player: None,
            player_error: None,
            texture: Some(tex),
            last_serial: 1,
            last_frame: Some(Arc::new(DecodedFrame { serial: 1, pts_s: 8.4, width: w as u32, height: h as u32, rgba })),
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
            fullscreen: false,
            name_draft,
            renaming: false,
            notes_draft: notes.clone(),
            notes_saved: notes,
            people_job: Job::default(),
            confirm_delete: false,
            edit_open,
            trim_start_s: 2.5,
            trim_end_s: (duration_s - 3.0).max(6.0),
            guide,
            export_job: Job::default(),
            export_progress: Arc::new(AtomicU32::new(0)),
            last_saved_copy: None,
            status_note: None,
            fixture: true,
        }
    }

    fn start_player(&mut self, ctx: &egui::Context, autoplay: bool) {
        if self.fixture {
            return;
        }
        self.player = None;
        self.player_error = None;
        // Reset frame mailbox and serial for each new player generation so reopening after rename never ignores frame 1.
        self.last_serial = 0;
        self.last_frame = None;
        self.texture = None;
        let sink: Arc<dyn AudioSink> = Arc::new(SoundAudioSink(orbiters_sound::PcmStream::start()));
        sink.set_volume(self.volume);
        sink.set_muted(self.muted);
        let repaint_ctx = ctx.clone();
        let on_frame = Arc::new(move || repaint_ctx.request_repaint());
        match VideoPlayer::open(self.path.clone(), autoplay, Some(sink), on_frame) {
            Ok(p) => {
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
            if self.people.is_empty() && !found.is_empty() {
                self.people = found;
            }
        }
        if let Some(res) = self.export_job.take() {
            match res {
                Ok(saved) => {
                    self.last_saved_copy = Some(saved.path.clone());
                    let msg = if saved.stream_copied {
                        tr("Saved trimmed copy (lossless).")
                    } else {
                        tr("Saved edited video copy.")
                    };
                    self.status_note = Some((false, msg.into()));
                    outcome.changed = true;
                }
                Err(e) => {
                    if !e.is_empty() {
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
                let image = ColorImage::from_rgba_unmultiplied([frame.width as usize, frame.height as usize], &frame.rgba);
                match self.texture.as_mut() {
                    Some(tex) => tex.set(image, TextureOptions::LINEAR),
                    None => self.texture = Some(ctx.load_texture("video-viewer-frame", image, TextureOptions::LINEAR)),
                }
                self.last_frame = Some(frame);
            }
            if self.state.playing {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            }
        }
    }

    fn save_notes_if_changed(&mut self, outcome: &mut ViewerOutcome) {
        if self.notes_draft == self.notes_saved {
            return;
        }
        let next_notes = self.notes_draft.clone();
        if !self.fixture {
            let notes_copy = next_notes.clone();
            if let Err(e) = video_rec::update_video_meta(&self.path, |m| m.notes = notes_copy) {
                // Keep `notes_draft` dirty so the user can retry without losing their note.
                self.status_note = Some((true, tr!("Could not save video details: {error}", error = format!("{e:#}"))));
                return;
            }
        }
        self.notes_saved = next_notes;
        if let Some(Local::Video { notes, .. }) = self.entry.local.as_mut() {
            *notes = self.notes_saved.clone();
        }
        outcome.changed = true;
    }

    fn toggle_favorite(&mut self, outcome: &mut ViewerOutcome) {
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

    fn commit_rename(&mut self, ctx: &egui::Context, outcome: &mut ViewerOutcome) {
        self.renaming = false;
        let desired = self.name_draft.trim().to_string();
        if desired.is_empty() || self.fixture {
            return;
        }
        let cur_stem = self.path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if desired == cur_stem {
            return;
        }
        // Release the file handle on Windows before renaming, then reopen at the same position.
        let resume_pos = self.state.position_s;
        let was_playing = self.state.playing;
        self.player = None;
        match video_rec::rename_video(&self.path, &desired) {
            Ok(new_path) => {
                self.path = new_path.clone();
                self.entry.key = new_path.to_string_lossy().into();
                if let Some(Local::Video { path, .. }) = self.entry.local.as_mut() {
                    *path = new_path;
                }
                self.name_draft = self.path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
                self.status_note = Some((false, tr("Video renamed.").into()));
                outcome.changed = true;
            }
            Err(e) => {
                self.name_draft = cur_stem.to_string();
                self.status_note = Some((true, format!("{e:#}")));
            }
        }
        self.start_player(ctx, was_playing);
        if let Some(p) = &self.player {
            if resume_pos > 0.05 {
                p.seek(resume_pos);
            }
        }
    }

    fn save_current_frame(&mut self, outcome: &mut ViewerOutcome) {
        let Some(frame) = self.last_frame.as_ref().or_else(|| None) else {
            self.status_note = Some((true, tr("No video frame is ready to save yet.").into()));
            return;
        };
        if self.fixture {
            self.status_note = Some((false, tr("Saved frame to VRChat pictures.").into()));
            return;
        }
        let img = orbiters_ui::photo::Rgba8 { width: frame.width, height: frame.height, pixels: frame.rgba.clone() };
        match super::editor::files::save_video_frame(&self.entry.world_id, &self.entry.world_name, self.entry.taken, &img) {
            Ok(_) => {
                self.status_note = Some((false, tr("Saved frame to VRChat pictures.").into()));
                outcome.changed = true;
            }
            Err(e) => {
                self.status_note = Some((true, tr!("Could not save frame: {error}", error = format!("{e:#}"))));
            }
        }
    }

    fn start_export(&mut self, ctx: &egui::Context, quality: VideoQuality) {
        if self.export_job.running() || self.fixture {
            return;
        }
        let source = self.path.clone();
        let dur = self.state.duration_s.max(0.1);
        let start_s = self.trim_start_s.clamp(0.0, dur);
        let end_s = self.trim_end_s.clamp(start_s + 0.05, dur);
        let guide = self.guide;
        let prog = self.export_progress.clone();
        prog.store(0, Ordering::Relaxed);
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
                    cancel: None,
                },
                |p| {
                    prog.store((p.clamp(0.0, 1.0) * 1000.0) as u32, Ordering::Relaxed);
                    repaint.request_repaint();
                },
            )
            .map_err(|e| if orbiters_video::edit::is_edit_cancelled(&e) { String::new() } else { format!("{e:#}") })?;
            // Register inherited metadata (including favourite, note, people) and generate thumbnail off-thread
            // BEFORE reporting completion, so closing the viewer mid-export never orphans the copy's metadata.
            video_rec::remember_edited_video(&source, &saved);
            Ok(saved)
        });
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context, outcome: &mut ViewerOutcome) {
        let typing = ctx.memory(|m| m.focused().is_some());
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.renaming {
                self.renaming = false;
                return;
            }
            if self.confirm_delete {
                self.confirm_delete = false;
                return;
            }
            if self.fullscreen {
                self.fullscreen = false;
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
        if space {
            if let Some(p) = &self.player {
                p.toggle_play();
            } else {
                self.state.playing = !self.state.playing;
            }
        }
        if shift && left && self.neighbours.0 {
            outcome.step = Some(-1);
        } else if shift && right && self.neighbours.1 {
            outcome.step = Some(1);
        } else if left {
            let target = (self.state.position_s - 5.0).max(0.0);
            if let Some(p) = &self.player {
                p.seek(target);
            } else {
                self.state.position_s = target;
            }
        } else if right {
            let target = (self.state.position_s + 5.0).min(self.state.duration_s.max(0.0));
            if let Some(p) = &self.player {
                p.seek(target);
            } else {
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
            self.fullscreen = !self.fullscreen;
        }
    }

    /// Draws the video lightbox over the page and returns actions for `gallery.rs`.
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx) -> ViewerOutcome {
        let mut outcome = ViewerOutcome::default();
        let ctx = ui.ctx().clone();
        self.poll(&ctx, &mut outcome);
        self.handle_shortcuts(&ctx, &mut outcome);
        if outcome.closed {
            self.save_notes_if_changed(&mut outcome);
            return outcome;
        }

        let viewport = ctx.content_rect();
        orbiters_ui::front::area(&ctx, Id::unique("video-viewer-overlay"), Order::Foreground, true)
            .fixed_pos(viewport.min)
            .show(&ctx, |ui| {
                ui.set_min_size(viewport.size());
                let scrim = ui.interact(viewport, Id::unique("video-viewer-scrim"), Sense::click());
                ui.painter().rect_filled(viewport, 0.0, Color32::from_black_alpha(if self.fullscreen { 244 } else { 196 }));

                if self.fullscreen {
                    self.show_fullscreen(ui, viewport, &mut outcome);
                    return;
                }

                // Gallery neighbour chevrons on the backdrop edges.
                if self.neighbours.0 {
                    let prev_r = Rect::from_center_size(pos2(viewport.left() + 34.0, viewport.center().y), vec2(44.0, 44.0));
                    if IconButton::new(icons::CARET_LEFT, mark("Previous")).size(44.0, 20.0).backdrop(theme::black(0.45)).show_at(ui, prev_r).clicked() {
                        outcome.step = Some(-1);
                    }
                }
                if self.neighbours.1 {
                    let next_r = Rect::from_center_size(pos2(viewport.right() - 34.0, viewport.center().y), vec2(44.0, 44.0));
                    if IconButton::new(icons::CARET_RIGHT, mark("Next")).size(44.0, 20.0).backdrop(theme::black(0.45)).show_at(ui, next_r).clicked() {
                        outcome.step = Some(1);
                    }
                }

                // Centered modal surface matching Orbiters' lightbox proportions.
                let pad_x = if self.neighbours.0 || self.neighbours.1 { 72.0 } else { 28.0 };
                let max_w = (viewport.width() - pad_x * 2.0).clamp(540.0, 1220.0);
                let max_h = (viewport.height() - 48.0).clamp(440.0, 780.0);
                let modal = Rect::from_center_size(viewport.center(), vec2(max_w, max_h));

                // Click outside closes the lightbox.
                if scrim.clicked() && ctx.pointer_interact_pos().is_some_and(|p| !modal.contains(p)) {
                    self.save_notes_if_changed(&mut outcome);
                    outcome.closed = true;
                    return;
                }

                // Lightbox card frame (Orbiters surface + subtle border + soft shadow).
                let radius = theme::radius(20.0);
                ui.painter().rect_filled(modal.expand(1.0), radius, theme::white(0.08));
                ui.painter().rect_filled(modal, radius, theme::surface());

                // Split horizontally: video stage + transport on the left, details & Trim/Crop inspector on the right.
                let side_w = (modal.width() * 0.30).clamp(300.0, 356.0);
                let left_rect = Rect::from_min_max(modal.min + vec2(16.0, 16.0), pos2(modal.right() - side_w - 16.0, modal.bottom() - 16.0));
                let right_rect = Rect::from_min_max(pos2(modal.right() - side_w, modal.top() + 16.0), modal.max - vec2(16.0, 16.0));

                // Hairline divider between stage and inspector.
                ui.painter().line_segment(
                    [pos2(right_rect.left() - 8.0, modal.top() + 16.0), pos2(right_rect.left() - 8.0, modal.bottom() - 16.0)],
                    Stroke::new(1.0, theme::white(0.07)),
                );

                // Left side: video stage + transport bar below.
                let transport_h = 84.0;
                let stage_rect = Rect::from_min_max(left_rect.min, pos2(left_rect.right(), (left_rect.bottom() - transport_h - 10.0).max(left_rect.top() + 140.0)));
                let bar_rect = Rect::from_min_max(pos2(left_rect.left(), stage_rect.bottom() + 10.0), left_rect.max);

                self.paint_video_stage(ui, stage_rect);
                self.paint_transport_bar(ui, bar_rect, false);

                // Right side: details, actions, and inline Trim & Crop editor (no nested scroll area).
                let mut side = ui.new_child(UiBuilder::new().max_rect(right_rect).id_salt("video-viewer-side"));
                self.show_inspector(&mut side, cx, &mut outcome);
            });

        if outcome.closed {
            self.save_notes_if_changed(&mut outcome);
        }
        outcome
    }

    fn show_fullscreen(&mut self, ui: &mut Ui, viewport: Rect, outcome: &mut ViewerOutcome) {
        let bar_h = 84.0;
        let stage_rect = Rect::from_min_max(viewport.min + vec2(12.0, 12.0), pos2(viewport.right() - 12.0, viewport.bottom() - bar_h - 16.0));
        self.paint_video_stage(ui, stage_rect);

        let bar_w = (viewport.width() - 48.0).min(960.0);
        let bar_rect = Rect::from_center_size(pos2(viewport.center().x, viewport.bottom() - bar_h * 0.5 - 12.0), vec2(bar_w, bar_h));
        ui.painter().rect_filled(bar_rect, theme::radius(16.0), Color32::from_black_alpha(205));
        ui.painter().rect_stroke(bar_rect, theme::radius(16.0), Stroke::new(1.0, theme::white(0.10)), StrokeKind::Inside);
        self.paint_transport_bar(ui, bar_rect.shrink2(vec2(14.0, 6.0)), true);

        let close_r = Rect::from_min_size(pos2(viewport.right() - 52.0, viewport.top() + 16.0), vec2(36.0, 36.0));
        if IconButton::new(icons::X, mark("Close")).backdrop(theme::black(0.55)).show_at(ui, close_r).clicked() {
            self.fullscreen = false;
            outcome.closed = true;
        }
    }

    fn paint_video_stage(&mut self, ui: &mut Ui, rect: Rect) {
        let radius = theme::radius(14.0);
        ui.painter().rect_filled(rect, radius, Color32::from_rgb(10, 11, 15));
        ui.painter().rect_stroke(rect, radius, Stroke::new(1.0, theme::white(0.06)), StrokeKind::Inside);

        let stage_resp = ui.interact(rect, Id::unique("video-viewer-stage"), Sense::click());
        if stage_resp.clicked() {
            if let Some(p) = &self.player {
                p.toggle_play();
            } else {
                self.state.playing = !self.state.playing;
            }
        }
        stage_resp.on_hover_cursor(CursorIcon::PointingHand);

        if let Some(err) = self.player_error.as_deref().or(self.state.error.as_deref()) {
            widgets::text(
                ui.painter(),
                rect.center() - vec2(0.0, 10.0),
                Align2::CENTER_CENTER,
                &Txt::new(tr("Could not play this video"), 15.0).weight(weight::SEMIBOLD).color(theme::fg()),
            );
            widgets::text_truncated(
                ui.painter(),
                rect.center() + vec2(0.0, 14.0),
                Align2::CENTER_CENTER,
                &Txt::new(err, 12.0).color(theme::fg_3()),
                rect.width() - 32.0,
            );
            return;
        }

        if let Some(tex) = &self.texture {
            let sz = tex.size_vec2();
            let fit = fit_rect(rect.shrink(4.0), sz.x.max(1.0) / sz.y.max(1.0));
            ui.painter().image(
                tex.id(),
                fit,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );

            // Live crop / framing guide preview over the video picture when a guide is active in Edit mode.
            if self.edit_open && self.guide.is_active() {
                paint_crop_guide(ui.painter(), fit, self.state.width.max(16), self.state.height.max(16), self.guide);
            }

            // Subtle centered play indicator while paused.
            if !self.state.playing {
                let c = fit.center();
                ui.painter().circle_filled(c, 28.0, Color32::from_black_alpha(150));
                ui.painter().circle_stroke(c, 28.0, Stroke::new(1.5, theme::white(0.28)));
                widgets::icon(ui.painter(), c + vec2(2.0, 0.0), icons::PLAY, 22.0, Color32::WHITE);
            }
        } else {
            widgets::text(
                ui.painter(),
                rect.center(),
                Align2::CENTER_CENTER,
                &Txt::new(tr("Loading video…"), 13.5).color(theme::fg_3()),
            );
        }
    }

    fn paint_transport_bar(&mut self, ui: &mut Ui, rect: Rect, fullscreen_bar: bool) {
        let dur = self.state.duration_s.max(0.001);
        let pos = self.state.position_s.clamp(0.0, dur);

        // Top row of transport: interactive seek scrubber with trim range highlight when Edit is open.
        let scrub_rect = Rect::from_min_size(rect.min, vec2(rect.width(), 26.0));
        let scrub_resp = ui.interact(scrub_rect, Id::unique("video-viewer-scrubber"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
        if (scrub_resp.is_pointer_button_down_on() || scrub_resp.dragged()) && scrub_resp.interact_pointer_pos().is_some() {
            let px = scrub_resp.interact_pointer_pos().unwrap().x;
            let frac = ((px - scrub_rect.left()) / scrub_rect.width().max(1.0)).clamp(0.0, 1.0);
            let target = frac as f64 * dur;
            if let Some(p) = &self.player {
                p.seek(target);
            } else {
                self.state.position_s = target;
            }
        }

        let track = Rect::from_center_size(scrub_rect.center(), vec2(scrub_rect.width(), 6.0));
        let p = ui.painter();
        p.rect_filled(track, theme::radius(3.0), theme::white(0.12));

        // Trim range highlight when editing.
        if self.edit_open && self.state.duration_s > 0.05 {
            let a = (self.trim_start_s / dur).clamp(0.0, 1.0) as f32;
            let b = (self.trim_end_s / dur).clamp(a as f64, 1.0) as f32;
            let trim_r = Rect::from_min_max(
                pos2(track.left() + track.width() * a, track.top() - 2.0),
                pos2(track.left() + track.width() * b, track.bottom() + 2.0),
            );
            p.rect_filled(trim_r, theme::radius(4.0), theme::alpha(theme::accent(), 0.28));
            p.rect_stroke(trim_r, theme::radius(4.0), Stroke::new(1.2, theme::accent()), StrokeKind::Inside);
        }

        let frac = (pos / dur).clamp(0.0, 1.0) as f32;
        let fill_w = (track.width() * frac).max(0.0);
        if fill_w > 0.5 {
            p.rect_filled(Rect::from_min_size(track.min, vec2(fill_w, track.height())), theme::radius(3.0), theme::accent());
        }
        let knob_x = track.left() + track.width() * frac;
        let knob_r = if scrub_resp.hovered() || scrub_resp.dragged() { 7.5 } else { 6.0 };
        p.circle_filled(pos2(knob_x, track.center().y), knob_r, Color32::WHITE);

        // Bottom row of transport: play/pause, step back/forward, timecode, mute + volume, loop, fullscreen.
        let row_y = scrub_rect.bottom() + 10.0;
        let btn_sz = 34.0;
        let mut x = rect.left();

        let play_r = Rect::from_min_size(pos2(x, row_y), vec2(btn_sz, btn_sz));
        let (play_icon, play_lbl) = if self.state.playing { (icons::PAUSE, mark("Pause")) } else { (icons::PLAY, mark("Play")) };
        if IconButton::new(play_icon, play_lbl).size(btn_sz, 17.0).backdrop(theme::white(0.08)).show_at(ui, play_r).clicked() {
            if let Some(pl) = &self.player {
                pl.toggle_play();
            } else {
                self.state.playing = !self.state.playing;
            }
        }
        x += btn_sz + 6.0;

        let step_back_r = Rect::from_min_size(pos2(x, row_y), vec2(30.0, btn_sz));
        if IconButton::new(icons::SKIP_BACK, mark("Previous frame")).size(30.0, 15.0).show_at(ui, step_back_r).clicked() {
            if let Some(pl) = &self.player {
                pl.step_frame(-1);
            }
        }
        x += 32.0;

        let step_fwd_r = Rect::from_min_size(pos2(x, row_y), vec2(30.0, btn_sz));
        if IconButton::new(icons::SKIP_FORWARD, mark("Next frame")).size(30.0, 15.0).show_at(ui, step_fwd_r).clicked() {
            if let Some(pl) = &self.player {
                pl.step_frame(1);
            }
        }
        x += 38.0;

        let time_str = format!("{} / {}", format_time(pos), format_time(self.state.duration_s));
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
            self.fullscreen = !self.fullscreen;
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

        // Compact volume bar (76 px wide) + mute icon button.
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
    }

    fn show_inspector(&mut self, ui: &mut Ui, cx: &mut Cx, outcome: &mut ViewerOutcome) {
        let ctx = ui.ctx().clone();
        let w = ui.available_width();

        // Top row: title (or inline rename input) + favourite star + close button.
        ui.horizontal(|ui| {
            let right_btns_w = 34.0 * 3.0 + 12.0;
            let title_w = (w - right_btns_w).max(120.0);
            if self.renaming {
                let resp = widgets::text_field(ui, "video-rename-input", &mut self.name_draft, tr("Video name"), title_w - 6.0, false);
                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    self.commit_rename(&ctx, outcome);
                }
            } else {
                let (tr_rect, tr_resp) = ui.allocate_exact_size(vec2(title_w, 34.0), Sense::click());
                widgets::text_truncated(
                    ui.painter(),
                    pos2(tr_rect.left(), tr_rect.center().y),
                    Align2::LEFT_CENTER,
                    &Txt::new(&self.name_draft, 15.0).weight(weight::SEMIBOLD).color(theme::fg()),
                    title_w - 4.0,
                );
                if tr_resp.double_clicked() {
                    self.renaming = true;
                }
            }

            if self.renaming {
                if IconButton::new(icons::CHECK, mark("Save name")).size(32.0, 15.0).backdrop(theme::alpha(theme::accent(), 0.22)).show(ui).clicked() {
                    self.commit_rename(&ctx, outcome);
                }
            } else if IconButton::new(icons::PENCIL_SIMPLE, mark("Rename video")).size(32.0, 15.0).show(ui).clicked() {
                self.renaming = true;
            }

            let fav_btn = if self.favorite {
                IconButton::new(icons::STAR, mark("Remove from favourites")).size(32.0, 16.0).backdrop(theme::alpha(theme::WARN, 0.25))
            } else {
                IconButton::new(icons::STAR, mark("Add to favourites")).size(32.0, 16.0)
            };
            if fav_btn.show(ui).clicked() {
                self.toggle_favorite(outcome);
            }

            if IconButton::new(icons::X, mark("Close")).size(32.0, 16.0).show(ui).clicked() {
                outcome.closed = true;
            }
        });

        ui.add_space(6.0);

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
            let (mr, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
            widgets::text_truncated(ui.painter(), pos2(mr.left(), mr.center().y), Align2::LEFT_CENTER, &Txt::new(line, 12.5).color(theme::fg_3()), w);
        }

        // People present in the instance at recording time.
        if !self.people.is_empty() {
            ui.add_space(6.0);
            let shown_people: Vec<&str> = self.people.iter().take(6).map(String::as_str).collect();
            let extra = self.people.len().saturating_sub(shown_people.len());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for person in shown_people {
                    let chip = Chip::new(person).icon(icons::USER);
                    let cw = chip.width(ui).min(w);
                    let (cr, _) = ui.allocate_exact_size(vec2(cw, 26.0), Sense::hover());
                    chip.show_at(ui, cr);
                }
                if extra > 0 {
                    let more = format!("+{extra}");
                    let chip = Chip::new(&more);
                    let cw = chip.width(ui);
                    let (cr, _) = ui.allocate_exact_size(vec2(cw, 26.0), Sense::hover());
                    chip.show_at(ui, cr);
                }
            });
        }

        ui.add_space(10.0);

        // Editable notes field (auto-saves on blur / Enter).
        let notes_resp = widgets::text_field(ui, "video-notes-input", &mut self.notes_draft, tr("Add a note…"), w, false);
        if notes_resp.lost_focus() {
            self.save_notes_if_changed(outcome);
        }

        ui.add_space(12.0);

        // Action buttons (Trim & crop, Save frame, Copy, Show in folder, Open in system player, Delete).
        // Orbiters Share routes are hidden here because Orbiters' API carries pictures and 3D captures only.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            let edit_variant = if self.edit_open { Variant::Primary } else { Variant::Secondary };
            if Button::new(tr("Trim & crop")).icon(icons::CROP).variant(edit_variant).size(Size::Sm).show(ui).clicked() {
                self.edit_open = !self.edit_open;
            }
            if Button::new(tr("Save frame")).icon(icons::CAMERA).variant(Variant::Secondary).size(Size::Sm).enabled(self.last_frame.is_some()).show(ui).clicked() {
                self.save_current_frame(outcome);
            }
            if Button::new(tr("Copy")).icon(icons::COPY).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                outcome.copy_file = Some(self.path.clone());
                self.status_note = Some((false, tr("Video copied to clipboard.").into()));
            }
            if Button::new(tr("Show in folder")).icon(icons::FOLDER_OPEN).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                if !self.fixture {
                    let res = super::editor::files::reveal(&self.path);
                    cx.run(&ctx, res);
                }
            }
            if IconButton::new(icons::ARROW_SQUARE_OUT, mark("Open in system player")).size(30.0, 15.0).show(ui).clicked() {
                if !self.fixture {
                    let res = crate::controller::open_path(&self.path);
                    cx.run(&ctx, res);
                }
            }
            let del_resp = IconButton::new(icons::TRASH, mark("Delete video")).size(30.0, 15.0).danger().show(ui);
            if widgets::pressed_fresh(&del_resp) {
                self.confirm_delete = !self.confirm_delete;
            }
        });

        // Two-step inline delete confirmation.
        if self.confirm_delete {
            ui.add_space(8.0);
            let box_h = 40.0;
            let (br, _) = ui.allocate_exact_size(vec2(w, box_h), Sense::hover());
            ui.painter().rect_filled(br, theme::radius(10.0), theme::alpha(theme::DANGER, 0.14));
            ui.painter().rect_stroke(br, theme::radius(10.0), Stroke::new(1.0, theme::alpha(theme::DANGER, 0.35)), StrokeKind::Inside);
            let mut du = ui.new_child(UiBuilder::new().max_rect(br.shrink2(vec2(10.0, 4.0))).id_salt("video-delete-confirm"));
            du.horizontal_centered(|ui| {
                widgets::text(ui.painter(), pos2(ui.cursor().left(), ui.max_rect().center().y), Align2::LEFT_CENTER, &Txt::new(tr("Delete this video?"), 12.5).color(theme::fg()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).show(ui).clicked() {
                        self.confirm_delete = false;
                    }
                    if Button::new(tr("Delete")).variant(Variant::Danger).size(Size::Sm).confirm(ui) {
                        self.confirm_delete = false;
                        if !self.fixture {
                            // Drop player first so Windows releases the file handle immediately.
                            self.player = None;
                            match video_rec::delete_video(&self.path) {
                                Ok(()) => {
                                    outcome.changed = true;
                                    outcome.closed = true;
                                }
                                Err(e) => {
                                    self.status_note = Some((true, tr!("Could not delete video: {error}", error = format!("{e:#}"))));
                                    self.start_player(&ctx, false);
                                }
                            }
                        } else {
                            outcome.closed = true;
                        }
                    }
                });
            });
        }

        // Inline Trim & Crop editor section.
        if self.edit_open {
            ui.add_space(12.0);
            widgets::separator(ui);
            ui.add_space(8.0);
            self.show_edit_panel(ui, cx.snap.settings.video.quality, outcome);
        }

        // Status / feedback note at bottom of inspector.
        if let Some((is_err, msg)) = self.status_note.clone() {
            ui.add_space(10.0);
            let tint = if is_err { theme::DANGER } else { theme::OK };
            let (nr, _) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
            ui.painter().rect_filled(nr, theme::radius(10.0), theme::alpha(tint, 0.14));
            ui.painter().rect_stroke(nr, theme::radius(10.0), Stroke::new(1.0, theme::alpha(tint, 0.30)), StrokeKind::Inside);
            widgets::text_truncated(
                ui.painter(),
                pos2(nr.left() + 10.0, nr.center().y),
                Align2::LEFT_CENTER,
                &Txt::new(msg, 12.0).color(theme::fg()),
                w - 20.0,
            );
            if let Some(copy_path) = self.last_saved_copy.clone() {
                ui.add_space(6.0);
                if Button::new(tr("Open copy")).icon(icons::PLAY).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                    outcome.open_edited = Some(copy_path);
                }
            }
        }
    }

    fn show_edit_panel(&mut self, ui: &mut Ui, quality: VideoQuality, _outcome: &mut ViewerOutcome) {
        let ctx = ui.ctx().clone();
        let w = ui.available_width();
        let dur = self.state.duration_s.max(0.1);
        self.trim_start_s = self.trim_start_s.clamp(0.0, (dur - 0.1).max(0.0));
        self.trim_end_s = self.trim_end_s.clamp((self.trim_start_s + 0.1).min(dur), dur);

        // Trim header + "Set start" / "Set end" at playhead.
        ui.horizontal(|ui| {
            let (lr, _) = ui.allocate_exact_size(vec2(72.0, 26.0), Sense::hover());
            widgets::text(ui.painter(), pos2(lr.left(), lr.center().y), Align2::LEFT_CENTER, &Txt::new(tr("Trim"), 13.0).weight(weight::SEMIBOLD).color(theme::fg()));
            if Button::new(tr("Set start")).variant(Variant::Ghost).size(Size::Sm).show(ui).clicked() {
                self.trim_start_s = self.state.position_s.clamp(0.0, (self.trim_end_s - 0.1).max(0.0));
            }
            if Button::new(tr("Set end")).variant(Variant::Ghost).size(Size::Sm).show(ui).clicked() {
                self.trim_end_s = self.state.position_s.clamp((self.trim_start_s + 0.1).min(dur), dur);
            }
        });

        // Start & End range sliders.
        let mut s_val = self.trim_start_s as f32;
        if widgets::slider(ui, "video-trim-start", &mut s_val, 0.0..=((self.trim_end_s - 0.1).max(0.0) as f32), 0.1, |v| format_time(v as f64)) {
            self.trim_start_s = s_val as f64;
            if let Some(p) = &self.player {
                p.seek(self.trim_start_s);
            }
        }
        let mut e_val = self.trim_end_s as f32;
        if widgets::slider(ui, "video-trim-end", &mut e_val, ((self.trim_start_s + 0.1).min(dur) as f32)..=(dur as f32), 0.1, |v| format_time(v as f64)) {
            self.trim_end_s = e_val as f64;
        }

        ui.add_space(8.0);
        let (cr, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
        widgets::text(ui.painter(), pos2(cr.left(), cr.center().y), Align2::LEFT_CENTER, &Txt::new(tr("Crop & framing"), 13.0).weight(weight::SEMIBOLD).color(theme::fg()));
        ui.add_space(4.0);

        // Framing guide crop chips (same presets as camera framing guides).
        const GUIDES: [FramingGuide; 11] = [
            FramingGuide::None,
            FramingGuide::Ratio1x1,
            FramingGuide::Ratio4x5,
            FramingGuide::Ratio9x16,
            FramingGuide::Ratio191x1,
            FramingGuide::Ratio16x9,
            FramingGuide::Film133,
            FramingGuide::Film166,
            FramingGuide::Film177,
            FramingGuide::Film185,
            FramingGuide::Film235,
        ];
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
            for g in GUIDES {
                let lbl = g.ratio_label().unwrap_or_else(|| tr("Original"));
                let chip = Chip::new(lbl).selected(self.guide == g);
                let cw = chip.width(ui);
                let (r, _) = ui.allocate_exact_size(vec2(cw, 26.0), Sense::hover());
                if chip.show_at(ui, r).response.clicked() {
                    self.guide = g;
                }
            }
        });

        ui.add_space(8.0);

        let has_crop = compute_edit_crop(self.state.width.max(16), self.state.height.max(16), self.guide, None).is_some();
        let has_trim = self.trim_start_s > 0.05 || self.trim_end_s + 0.05 < dur;
        let can_export = (has_crop || has_trim) && !self.export_job.running();

        let mode_hint = if has_crop {
            tr("Saves a new cropped copy (GPU re-encode).")
        } else {
            tr("Saves a new trimmed copy without re-encoding when possible.")
        };
        let (hr, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
        widgets::text_truncated(ui.painter(), pos2(hr.left(), hr.center().y), Align2::LEFT_CENTER, &Txt::new(mode_hint, 11.5).color(theme::fg_3()), w);

        ui.add_space(6.0);

        if self.export_job.running() {
            let frac = (self.export_progress.load(Ordering::Relaxed) as f32 / 1000.0).clamp(0.0, 1.0);
            widgets::progress(ui, Id::unique("video-export-progress"), frac, 6.0);
            let (pr, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
            widgets::text(
                ui.painter(),
                pos2(pr.left(), pr.center().y),
                Align2::LEFT_CENTER,
                &Txt::new(tr!("Saving copy… {percent}%", percent = (frac * 100.0).round() as u32), 12.0).color(theme::fg_2()),
            );
        } else {
            ui.horizontal(|ui| {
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

fn fit_rect(bounds: Rect, aspect: f32) -> Rect {
    let aspect = aspect.clamp(0.2, 5.0);
    let bw = bounds.width().max(1.0);
    let bh = bounds.height().max(1.0);
    let (w, h) = if bw / bh > aspect { (bh * aspect, bh) } else { (bw, bw / aspect) };
    Rect::from_center_size(bounds.center(), vec2(w, h))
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
    // Top, bottom, left, right matte bars around the crop area.
    if inner.top() > frame_rect.top() {
        painter.rect_filled(Rect::from_min_max(frame_rect.min, pos2(frame_rect.right(), inner.top())), 0.0, dim);
    }
    if inner.bottom() < frame_rect.bottom() {
        painter.rect_filled(Rect::from_min_max(pos2(frame_rect.left(), inner.bottom()), frame_rect.max), 0.0, dim);
    }
    if inner.left() > frame_rect.left() {
        painter.rect_filled(Rect::from_min_max(pos2(frame_rect.left(), inner.top()), pos2(inner.left(), inner.bottom())), 0.0, dim);
    }
    if inner.right() < frame_rect.right() {
        painter.rect_filled(Rect::from_min_max(pos2(inner.right(), inner.top()), pos2(frame_rect.right(), inner.bottom())), 0.0, dim);
    }
    painter.rect_stroke(inner, 0.0, Stroke::new(1.5, theme::accent()), StrokeKind::Inside);
    if let Some(lbl) = guide.ratio_label() {
        widgets::text(
            painter,
            pos2(inner.left() + 8.0, inner.top() + 8.0),
            Align2::LEFT_TOP,
            &Txt::new(lbl, 11.5).weight(weight::SEMIBOLD).color(Color32::WHITE),
        );
    }
}

pub fn format_time(seconds: f64) -> String {
    let total = seconds.max(0.0).round() as u64;
    let mins = total / 60;
    let secs = total % 60;
    format!("{mins}:{secs:02}")
}
