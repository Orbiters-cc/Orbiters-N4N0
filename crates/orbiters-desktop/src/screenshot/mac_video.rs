//! Videos played and edited on a Mac (branch mac/b1213-video-ui), on real video files and the real player (AVFoundation on a Mac, Media
//! Foundation on Windows), driven by presses on the controls where they were drawn and by the viewer's keys:
//! - `mac-video-gallery`: Photos & captures listing the videos of the videos folder, each with the thumbnail its listing made;
//! - `mac-video-playing`: a video's card pressed, its viewer playing;
//! - `mac-video-paused-seek`: paused, five seconds on, a frame forward and one back;
//! - `mac-video-trim-crop`: Trim & crop, its start and end set at the playhead, cropped to 9:16;
//! - `mac-video-exported`: Save copy pressed and done (a Mac encodes every copy again);
//! - `mac-video-copy-open`: Open copy pressed: the copy plays;
//! - `mac-video-opening`, `mac-video-closing`: the video's tile clicked, its window on its way out of it, and on its way back (`--sequence` for the way);
//! - `mac-video-full-screen`: the button pressed, the video over the whole window, its controls still there;
//! - `mac-video-folders`: Manage folders, the videos folder among the folders always included;
//! - `mac-manual-3d-card`: the capture element's Manual 3D pic card, as a Mac's desktop says where it starts.
//!
//! The videos: `ORBITERS_SCREENSHOT_VIDEOS` (a folder of `.mp4`s), else the 2-second fixture of the tests. Each scene copies them into its own folder
//! among the harness's private ones, so a copy one scene saves is not in another's gallery, and nothing of the source folder changes. The viewer plays
//! without sound ([`crate::pages::gallery::State::stage_silent_videos`]): nothing reaches this computer's speakers.

use super::{Page, Scenario};
use crate::app::App;
use egui::{Event, Key, Modifiers, Pos2};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub(super) const NAMES: [&str; 11] = [
    "mac-video-gallery",
    "mac-video-playing",
    "mac-video-paused-seek",
    "mac-video-trim-crop",
    "mac-video-exported",
    "mac-video-copy-open",
    "mac-video-folders",
    "mac-manual-3d-card",
    "mac-video-opening",
    "mac-video-closing",
    "mac-video-full-screen",
];

/// The frame the viewer opens on (the list read and its thumbnails drawn before it).
const OPEN: u32 = 60;

fn frames(name: &str) -> u32 {
    match name {
        "mac-video-playing" => OPEN + 130,
        "mac-video-paused-seek" => OPEN + 160,
        "mac-video-trim-crop" => OPEN + 170,
        "mac-video-exported" => OPEN + 220,
        "mac-video-copy-open" => OPEN + 330,
        "mac-video-opening" => OPEN + 9,
        "mac-video-closing" => OPEN + 110,
        "mac-video-full-screen" => OPEN + 120,
        _ => 150,
    }
}

/// Where a scene's videos are: its own copy of them.
fn scene_dir(name: &str) -> PathBuf {
    orbiters_core::paths::stand_ins().join("mac-videos").join(name)
}

/// The videos the scenes show, newest last modified first as the gallery orders them.
fn sources() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::env::var_os("ORBITERS_SCREENSHOT_VIDEOS")
        .map(PathBuf::from)
        .and_then(|dir| std::fs::read_dir(dir).ok())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| orbiters_video::is_finished_video(p))
        .collect();
    if found.is_empty() {
        found.push(crate::screenshot::crate_folder().join("src/controller/testdata/dusk-320x180-2s.mp4"));
    }
    found.sort();
    found
}

/// Copies the videos into the scene's folder, their dates kept (the gallery's order and its day headings).
fn fill(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::create_dir_all(dir);
    for source in sources() {
        let Some(name) = source.file_name() else { continue };
        let to = dir.join(name);
        if std::fs::copy(&source, &to).is_ok() {
            if let Ok(modified) = std::fs::metadata(&source).and_then(|m| m.modified()) {
                let _ = std::fs::File::options().write(true).open(&to).and_then(|f| f.set_modified(modified));
            }
        }
    }
}

/// The video the viewer scenes open: the longest one (a trim needs room), its key as the gallery has it.
fn opened(dir: &Path) -> Option<PathBuf> {
    let mut videos: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| orbiters_video::is_finished_video(p)).collect();
    videos.sort_by(|a, b| {
        let length = |p: &Path| orbiters_video::probe_mp4(p).map_or(0.0, |i| i.duration_s);
        length(b).total_cmp(&length(a))
    });
    videos.into_iter().next()
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios[0].snapshot.clone();
    for name in NAMES {
        let mut snapshot = base.clone();
        let dir = scene_dir(name);
        fill(&dir);
        snapshot.settings.video.dir = dir;
        scenarios.push(Scenario {
            name,
            page: Page::Sessions,
            snapshot,
            frames: frames(name),
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        });
    }
}

fn key(key: Key) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

/// Waits (at most `most`) until `done` says so: real time for the threads that read the list, decode the video or save the copy.
fn wait(most: Duration, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + most;
    while !done() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Where the control labelled `label` was drawn on the last frame (pressed on this one).
fn press(ctx: &egui::Context, label: &str) -> Option<Pos2> {
    let found = orbiters_ui::widgets::control(ctx, label).map(|(rect, _)| rect.center());
    if found.is_none() {
        eprintln!("mac-video: no control {label:?} on this frame");
    }
    found
}

/// This frame of a scene: what is pressed (released on the next frame by the caller) and the keys typed. Each frame takes at least a sixtieth of
/// a second of real time, so that a playing video moves as the scene's own clock does.
pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str, f: u32, events: &mut Vec<Event>) -> Option<Pos2> {
    // Only its own scene has VRChat's camera from a Mac's engine (nothing else of the harness asks the engine).
    if f == 0 && cfg!(target_os = "macos") {
        orbiters_core::here::engine_gives_camera(name == "mac-manual-3d-card");
    }
    if !NAMES.contains(&name) {
        return None;
    }
    std::thread::sleep(Duration::from_millis(16));
    if f == 0 {
        orbiters_ui::widgets::watch_controls();
        app.sessions_mut().gallery_mut().stage_silent_videos();
        if name == "mac-manual-3d-card" {
            // The engine of a Mac gives VRChat's camera (0.1.15 and later, above): the capture element shows its actions, not where captures come from.
            app.open_capture(crate::pages::capture::Part::Actions, 0.0);
        }
        // The list read, its thumbnails made, before anything is drawn (a first listing makes them: `video_rec::scan_videos`).
        let dir = scene_dir(name);
        let _ = crate::controller::video_rec::scan_videos(&dir);
    }
    if name == "mac-manual-3d-card" {
        return None;
    }
    if name == "mac-video-folders" {
        return (f == OPEN).then(|| press(ctx, "Manage folders")).flatten();
    }
    if name == "mac-video-gallery" {
        return None;
    }
    if f == OPEN {
        if let Some(video) = opened(&scene_dir(name)) {
            // Clicked where its tile is, as a person does.
            if let Some(r) = app.sessions_mut().gallery_mut().card_at(&video.to_string_lossy()).filter(|_| matches!(name, "mac-video-opening" | "mac-video-closing")) {
                return Some(r.center());
            }
            app.sessions_mut().gallery_mut().open_key(ctx, &video.to_string_lossy());
        }
        return None;
    }
    let at = f.saturating_sub(OPEN);
    let editing = matches!(name, "mac-video-trim-crop" | "mac-video-exported" | "mac-video-copy-open");
    match (name, at) {
        // Playing: real playback under way before the picture.
        ("mac-video-playing", 120) => wait(Duration::from_secs(5), || app_position(app).is_some_and(|p| p > 1.0)),
        ("mac-video-closing", 100) => events.push(key(Key::Escape)),
        ("mac-video-full-screen", 20) => wait(Duration::from_secs(5), || app_position(app).is_some_and(|p| p > 0.2)),
        ("mac-video-full-screen", 60) => return press(ctx, "Fullscreen"),
        // Paused, five seconds on, a frame forward and one back (each way of stepping), then one forward: paused between keyframes.
        ("mac-video-paused-seek", 20) => wait(Duration::from_secs(5), || app_position(app).is_some_and(|p| p > 0.2)),
        ("mac-video-paused-seek", 30) => events.push(key(Key::Space)),
        ("mac-video-paused-seek", 45) => events.push(key(Key::ArrowRight)),
        ("mac-video-paused-seek", 75) => events.push(key(Key::Period)),
        ("mac-video-paused-seek", 95) => events.push(key(Key::Comma)),
        ("mac-video-paused-seek", 115) => events.push(key(Key::Period)),
        // Trim & crop: paused, the editor opened, its start set five seconds on and its end five more on, at the playhead, the 9:16 guide chosen.
        (_, 20) if editing => wait(Duration::from_secs(5), || app_position(app).is_some_and(|p| p > 0.2)),
        (_, 30) if editing => events.push(key(Key::Space)),
        (_, 40) if editing => return press(ctx, "Trim & crop"),
        (_, 60) if editing => events.push(key(Key::ArrowRight)),
        (_, 80) if editing => return press(ctx, "Set start"),
        (_, 95) if editing => events.push(key(Key::ArrowRight)),
        (_, 115) if editing => return press(ctx, "Set end"),
        (_, 130) if editing => return press(ctx, "9:16"),
        // Saved: the copy made (encoded again on a Mac), then opened.
        ("mac-video-exported" | "mac-video-copy-open", 150) => return press(ctx, "Save copy"),
        ("mac-video-exported" | "mac-video-copy-open", 155) => wait(Duration::from_secs(60), || !exporting(app)),
        ("mac-video-copy-open", 200) => return press(ctx, "Open copy"),
        ("mac-video-copy-open", 320) => wait(Duration::from_secs(5), || app_position(app).is_some_and(|p| p > 0.5)),
        _ => {}
    }
    None
}

fn app_position(app: &mut App) -> Option<f64> {
    app.sessions_mut().gallery_mut().video_viewer.as_ref().and_then(|v| v.player_position())
}

fn exporting(app: &mut App) -> bool {
    app.sessions_mut().gallery_mut().video_viewer.as_ref().is_some_and(|v| v.exporting())
}
