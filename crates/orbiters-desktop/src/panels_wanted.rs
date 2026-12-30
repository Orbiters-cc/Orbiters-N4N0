//! Whether the desktop's panels are wanted, read from the state alone: below the overlay that shows them and the recorder that
//! waits for their badge (`layers`, batch 1214).

use crate::state::Snapshot;

/// Whether the desktop's panels are wanted: VRChat runs on this computer in desktop mode (without SteamVR, or with SteamVR running while VRChat
/// says it is in desktop mode: the person is at the screen, verify2-r15 S5), and the settings say so: a menu around VRChat's, its camera's
/// tiles, or translation (whose translations the desktop's process shows, menus or none: verify-r15). So does a flow that starts by how VRChat
/// runs, or by what is said: that process counts its window's pictures, and shows that the microphone is open (batch 1239).
///
/// On a Mac, where the app sees no process of VRChat's: the person's own VRChat runs under the engine, and a menu around VRChat's is wanted, or its camera's tiles where
/// its engine gives VRChat's stream camera, or translation. Not over the tiny window of a VRChat played in the headset (`orbiters_core::mac_vr`).
pub fn wanted_on_desktop(snap: &Snapshot) -> bool {
    let here = orbiters_core::here::HERE;
    if cfg!(target_os = "macos") {
        let headset = snap.launcher.game == orbiters_core::launcher::Game::Running(orbiters_core::launcher::LaunchMode::Vr);
        return here.desktop_panels && snap.launcher.desktop_game.is_some() && !headset && (!snap.steamvr.running || snap.n4n0.desktop_mode)
            && (snap.settings.orbit.any() || snap.camera_column() || desk_translate_reads(&snap.settings.translate) || snap.video_rec.desktop_badge);
    }
    here.desktop_panels
        && snap.vrchat.running
        && !snap.vrchat.remote
        && (!snap.steamvr.running || snap.n4n0.desktop_mode)
        && (snap.settings.orbit.any() || snap.settings.orbit.camera_tiles || desk_translate_reads(&snap.settings.translate) || desktop_badge_wanted(snap) || snap.senses.frames || crate::senses_view::listens(snap))
}

/// Whether the desktop follows VRChat's menus at all, by its keys and its window's pictures (batch 1304): with something of ours round one of them, or
/// for what depends on one being up. Translations are not drawn over a menu; and VRChat's camera, `camera_tools` round it wanted, is looked for as its
/// menu closes when nothing (`camera_said`, OSC) tells that it opened. Otherwise nothing is read for them.
pub fn follows_menus(settings: &orbiters_core::settings::Settings, camera_tools: bool, camera_said: Option<bool>) -> bool {
    settings.orbit.any() || desk_translate_reads(&settings.translate) || camera_tools && camera_said.is_none()
}

/// A video recording on the desktop is shown by the floating badge, which only the desktop's panels' process shows: while one
/// starts or records, that process runs whatever the other settings say, and a recording nobody can show never hangs (REC-07).
pub fn desktop_badge_wanted(snap: &Snapshot) -> bool {
    snap.video_rec.desktop_badge && matches!(snap.video_rec.state, crate::state::VideoRecState::Starting | crate::state::VideoRecState::Recording)
}

/// Whether the desktop reads VRChat's window for translation (`overlay::orbit::desk_translate::reads_window`): where a window's text can be read ([`orbiters_core::here`]).
pub fn desk_translate_reads(settings: &orbiters_core::settings::TranslateSettings) -> bool {
    settings.enabled && settings.window_on && orbiters_core::here::HERE.window_text
}
