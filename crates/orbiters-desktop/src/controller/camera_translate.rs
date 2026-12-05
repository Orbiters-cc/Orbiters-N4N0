//! The Translate tile by VRChat's camera (batch 1206): what pressing it and closing the camera do. Kept in one place for every
//! place that has the tile (in VR beside the camera panel, on the desktop beside VRChat's window), so the two never disagree.
//!
//! Enzo, in his headset (2026-12-05): "it seems to get stuck asking me to change the camera mode, even if it could do it itself",
//! "if the translation was off, it doesn't turn it on", and "after closing the camera it opened the handed translation, which I never
//! asked for". So:
//!
//! - **Pressed (on)**: VRChat's camera is switched to what the reader needs by Orbiters itself, over VRChat's OSC camera endpoints:
//!   `/usercamera/Mode` 2 (Stream) and `/usercamera/Streaming` true (Spout Stream). How it was is remembered (the stream's owners,
//!   [`super::Controller::acquire_camera_stream`], shared with the 3D picture and the code scan) and put back when the tile stops.
//!   Nothing else is asked of the person; only when VRChat's OSC itself is off does the tile say which switch (`translate_words`).
//! - **One truth with the page** (batch 1207, Enzo: "it doesn't turn it on in the settings"): pressing the tile turns Translation on
//!   (the page's switch shows On while the camera translates); Stop, or the camera closing, puts it back as it was before the press.
//!   Turning Translation off on the page while the tile is on stops the tile too.
//! - **Stopped** (the tile again): the camera's mode and Spout Stream go back as they were, and Translation as it was.
//! - **The camera closed** (or VRChat closed, or the app started with the tile left on): the tile is off, and Translation is put back
//!   as it was when the tile was pressed (off if it was off). Closing the camera never opens another placement.

use orbiters_core::settings::TranslateSettings;

/// The owner index of the camera translator among the camera stream's owners (0: a recording, 1: the code scan).
pub(crate) const STREAM_OWNER: usize = 2;

/// What the tile's session remembers: Translation's switch when the tile was pressed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CameraTranslate {
    enabled_before: Option<bool>,
}

/// What the controller does about it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Step {
    /// Switch VRChat's camera to Stream with Spout Stream on (remembering how it was).
    Acquire,
    /// Put VRChat's camera back as it was (unless a recording or the code scan still needs it streaming).
    Release,
}

/// What a change of the settings asks for: the camera switched or put back, and a patch of the settings that keeps the tile and the page's
/// switch one truth (applied after this change, never inside it).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Followed {
    pub step: Option<Step>,
    pub patch: Option<serde_json::Value>,
}

impl CameraTranslate {
    /// The settings changed from `previous` to `now`: the tile pressed on or off (by the person, or by [`Self::camera_closed`]), or the
    /// page's switch turned while the tile is on.
    pub fn settings(&mut self, previous: &TranslateSettings, now: &TranslateSettings) -> Followed {
        match (previous.camera, now.camera) {
            (false, true) => {
                self.enabled_before = Some(previous.enabled);
                // Translation on with the tile: the page shows what runs.
                let patch = (!now.enabled).then(|| serde_json::json!({ "translate": { "enabled": true } }));
                Followed { step: Some(Step::Acquire), patch }
            }
            (true, false) => {
                // Translation back as it was before the press (when the page did not change it meanwhile to off).
                let patch = self.enabled_before.take().filter(|before| *before != now.enabled && now.enabled).map(|before| serde_json::json!({ "translate": { "enabled": before } }));
                Followed { step: Some(Step::Release), patch }
            }
            (true, true) if previous.enabled && !now.enabled => {
                // The page's switch off while the camera translates: the tile stops too (Translation stays off).
                self.enabled_before = None;
                Followed { step: None, patch: Some(serde_json::json!({ "translate": { "camera": false } })) }
            }
            _ => Followed::default(),
        }
    }

    /// VRChat's camera closed (or VRChat did, or the app starts): the settings' patch that ends the camera's translation and puts
    /// Translation back as it was when the tile was pressed. None when the tile is not on.
    pub fn camera_closed(&mut self, now: &TranslateSettings) -> Option<serde_json::Value> {
        if !now.camera {
            self.enabled_before = None;
            return None;
        }
        let mut patch = serde_json::json!({ "translate": { "camera": false } });
        if let Some(enabled) = self.enabled_before.take().filter(|b| *b != now.enabled) {
            patch["translate"]["enabled"] = enabled.into();
        }
        Some(patch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(enabled: bool, camera: bool) -> TranslateSettings {
        TranslateSettings { enabled, camera, ..Default::default() }
    }

    fn apply(s: &TranslateSettings, patch: &serde_json::Value) -> TranslateSettings {
        let mut s = s.clone();
        if let Some(c) = patch["translate"]["camera"].as_bool() {
            s.camera = c;
        }
        if let Some(e) = patch["translate"]["enabled"].as_bool() {
            s.enabled = e;
        }
        s
    }

    /// Batch 1206/1207, Enzo: the tile pressed with Translation off switches the camera by itself and turns Translation on (the page shows
    /// On); closing the camera leaves Translation off again, with no other placement opened.
    #[test]
    fn closing_the_camera_puts_translation_back_as_it_was() {
        let mut m = CameraTranslate::default();
        let off = settings(false, false);
        let pressed = settings(false, true);
        let f = m.settings(&off, &pressed);
        assert_eq!(f.step, Some(Step::Acquire), "pressed: the camera is switched by Orbiters");
        let on = apply(&pressed, f.patch.as_ref().expect("Translation turned on with the tile"));
        assert_eq!(on, settings(true, true), "the page's switch shows On");
        assert_eq!(m.settings(&pressed, &on), Followed::default(), "its own patch changes nothing more");
        let patch = m.camera_closed(&on).expect("the tile was on");
        let after = apply(&on, &patch);
        assert_eq!(after, off, "{patch}: back to off, so no held screen opens");
        assert_eq!(m.settings(&on, &after), Followed { step: Some(Step::Release), patch: None }, "the camera's mode goes back, nothing more");
        assert_eq!(m.camera_closed(&after), None, "closed again: nothing to do");
    }

    /// Stop on the tile: the camera goes back and Translation too (off, as before the press).
    #[test]
    fn stop_puts_translation_back_off() {
        let mut m = CameraTranslate::default();
        let off = settings(false, false);
        let pressed = settings(false, true);
        let on = apply(&pressed, &m.settings(&off, &pressed).patch.unwrap());
        let stopped = settings(true, false);
        let f = m.settings(&on, &stopped);
        assert_eq!(f.step, Some(Step::Release));
        assert_eq!(apply(&stopped, &f.patch.expect("Translation back off")), off);
    }

    /// The page's Translation switch turned off while the camera translates: the tile stops too, and stays stopped.
    #[test]
    fn the_page_switch_off_stops_the_tile() {
        let mut m = CameraTranslate::default();
        let off = settings(false, false);
        let pressed = settings(false, true);
        let on = apply(&pressed, &m.settings(&off, &pressed).patch.unwrap());
        let page_off = settings(false, true);
        let f = m.settings(&on, &page_off);
        assert_eq!(f.step, None);
        let after = apply(&page_off, &f.patch.expect("the tile goes off"));
        assert_eq!(after, off);
        assert_eq!(m.settings(&page_off, &after), Followed { step: Some(Step::Release), patch: None }, "the camera goes back; Translation stays off");
    }

    /// Translation on before the tile: the camera's close leaves it on (as before the tile), and the tile's Stop alone puts the camera back.
    #[test]
    fn translation_on_before_the_tile_stays_on() {
        let mut m = CameraTranslate::default();
        let on = settings(true, false);
        let pressed = settings(true, true);
        assert_eq!(m.settings(&on, &pressed), Followed { step: Some(Step::Acquire), patch: None });
        let patch = m.camera_closed(&pressed).unwrap();
        assert_eq!(apply(&pressed, &patch), on, "{patch}");
        // Stopped with the tile instead: the camera goes back, Translation untouched.
        let mut m = CameraTranslate::default();
        m.settings(&on, &pressed);
        assert_eq!(m.settings(&pressed, &on), Followed { step: Some(Step::Release), patch: None });
        assert_eq!(m.camera_closed(&on), None);
    }

    /// The tile left on from before a restart (no session remembered): the camera is not open at the start, so it goes off, and
    /// Translation is left as the person has it.
    #[test]
    fn a_tile_left_on_goes_off_at_the_start() {
        let mut m = CameraTranslate::default();
        let left = settings(true, true);
        let patch = m.camera_closed(&left).unwrap();
        assert_eq!(apply(&left, &patch), settings(true, false));
    }
}
