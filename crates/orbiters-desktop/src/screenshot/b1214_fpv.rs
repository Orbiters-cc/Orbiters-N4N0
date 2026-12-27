//! Batch 1214, first-person videos (appended to the scenario list):
//! - `capture-fpv-idle`: Photos & captures with its 4th card, "Record 1st person video", N4N0 menus off, 105 sessions
//!   in the sidebar count (item 16: the count never over "Photos & captures");
//! - `capture-fpv-menus`: the same with N4N0 menus on;
//! - `capture-fpv-recording`: a first-person video at 0:42, its card a Stop;
//! - `b1246-mic-off`, `b1246-mic-missing`: that video with its microphone turned off, and with none to hear; `b1246-mic-settings`: its row in Settings;
//! - `settings-fpv`: Settings' Video recording card with its two new switches.

use super::{Page, Scenario};
use crate::state::{VideoRecState, VideoRecStatus};

fn scene(name: &'static str, page: Page, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page, snapshot, frames: 120, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut base = scenarios[0].snapshot.clone();
    base.storage.sessions = 105;
    if cfg!(target_os = "macos") {
        // A Mac records the game of Home, and shows its card only then.
        (base.launcher.desktop_game, base.launcher.camera) = (Some(std::process::id()), true);
    }
    scenarios.push(scene("capture-fpv-idle", Page::Sessions, base.clone()));
    let mut menus = base.clone();
    menus.settings.video.first_person_menus = true;
    scenarios.push(scene("capture-fpv-menus", Page::Sessions, menus.clone()));
    let mut recording = menus.clone();
    recording.video_rec = VideoRecStatus {
        session: 7,
        state: VideoRecState::Recording,
        seconds: 42,
        source: Some("VRChat".into()),
        desktop_badge: true,
        first_person: true,
        with_menus: true,
        mic: true,
        mic_track: true,
        ..Default::default()
    };
    scenarios.push(scene("capture-fpv-recording", Page::Sessions, recording.clone()));
    let mut off = recording.clone();
    (off.video_rec.mic, off.settings.video.microphone) = (false, false);
    scenarios.push(scene("b1246-mic-off", Page::Sessions, off));
    let mut missing = recording;
    missing.video_rec.mic_missing = true;
    scenarios.push(scene("b1246-mic-missing", Page::Sessions, missing));
    let mut settings = base;
    settings.settings.video.overlay_record_button = true;
    scenarios.push(scene("settings-fpv", Page::Settings, settings.clone()));
    scenarios.push(scene("b1246-mic-settings", Page::Settings, settings));
}
