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
//!   Turning Translation off on the page while the tile is on stops the tile too. These follow **inside the same change of the
//!   settings** ([`CameraTranslate::settle`], called where the settings change): a follow-up change made afterwards left a moment with
//!   the tile off and Translation on (the held screen opened for it), and a quick Stop lost the follow-up for good (batch 1207's
//!   adversarial pass, findings 1, 2 and 7).
//! - **Stopped** (the tile again): the camera's mode and Spout Stream go back as they were, and Translation as it was.
//! - **The camera closed** (or VRChat closed, the app quits, or the app started with the tile left on): the tile is off, and
//!   Translation is put back as it was when the tile was pressed (off if it was off). Closing the camera never opens another placement.

use orbiters_core::settings::TranslateSettings;

/// The owner index of the camera translator among the camera stream's owners (0: a recording, 1: the code scan).
pub(crate) const STREAM_OWNER: usize = 2;

/// The camera's mode put back when VRChat did not say its mode at the press (OSCQuery not answered yet): Photo, the mode an open camera
/// has unless the person changed it. Never 0, which closes the camera (batch 1207's adversarial pass, finding 4).
pub(crate) const MODE_IF_UNKNOWN: i32 = 1;

/// What the tile's session remembers: Translation's switch when the tile was pressed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CameraTranslate {
    enabled_before: Option<bool>,
}

/// What the controller does about it, after the change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Switch VRChat's camera to Stream with Spout Stream on (remembering how it was).
    Acquire,
    /// Put VRChat's camera back as it was (unless a recording or the code scan still needs it streaming).
    Release,
}

impl CameraTranslate {
    /// The settings change from `previous` to `next` (not yet published): `next` made to keep the tile and the page's switch one truth,
    /// and what to do with VRChat's camera once it is published. The tile pressed on or off (by the person, or by the camera closing),
    /// or the page's switch turned off while the tile is on.
    pub fn settle(&mut self, previous: &TranslateSettings, next: &mut TranslateSettings) -> Option<Step> {
        match (previous.camera, next.camera) {
            (false, true) => {
                self.enabled_before = Some(previous.enabled);
                // Translation on with the tile: the page shows what runs.
                next.enabled = true;
                Some(Step::Acquire)
            }
            (true, false) => {
                let before = self.enabled_before.take();
                // Translation back as it was before the press, unless this very change set it (the page's switch).
                if next.enabled == previous.enabled {
                    if let Some(before) = before {
                        next.enabled = before;
                    }
                }
                Some(Step::Release)
            }
            (true, true) if previous.enabled && !next.enabled => {
                // The page's switch off while the camera translates: the tile stops too, and Translation stays off.
                self.enabled_before = None;
                next.camera = false;
                Some(Step::Release)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(enabled: bool, camera: bool) -> TranslateSettings {
        TranslateSettings { enabled, camera, ..Default::default() }
    }

    /// One change as the controller makes it: `change` applied, then settled.
    fn change(m: &mut CameraTranslate, from: &TranslateSettings, change: impl FnOnce(&mut TranslateSettings)) -> (TranslateSettings, Option<Step>) {
        let mut next = from.clone();
        change(&mut next);
        let step = m.settle(from, &mut next);
        (next, step)
    }

    /// Batch 1206/1207, Enzo: the tile pressed with Translation off switches the camera by itself and turns Translation on in the same
    /// change (the page shows On); closing the camera leaves Translation off again in the same change, so no held screen opens.
    #[test]
    fn closing_the_camera_puts_translation_back_as_it_was() {
        let mut m = CameraTranslate::default();
        let off = settings(false, false);
        let (on, step) = change(&mut m, &off, |s| s.camera = true);
        assert_eq!(step, Some(Step::Acquire), "pressed: the camera is switched by Orbiters");
        assert_eq!(on, settings(true, true), "the page's switch shows On with the tile, never a moment later");
        let (after, step) = change(&mut m, &on, |s| s.camera = false);
        assert_eq!(after, off, "back to off with the tile, so no held screen opens");
        assert_eq!(step, Some(Step::Release), "the camera's mode goes back");
        assert_eq!(change(&mut m, &after, |_| {}), (off, None), "nothing more");
    }

    /// Stop on the tile: the camera goes back and Translation too (off, as before the press).
    #[test]
    fn stop_puts_translation_back_off() {
        let mut m = CameraTranslate::default();
        let (on, _) = change(&mut m, &settings(false, false), |s| s.camera = true);
        assert_eq!(change(&mut m, &on, |s| s.camera = false), (settings(false, false), Some(Step::Release)));
    }

    /// The adversarial pass's finding 2: Stop pressed at once after the press (the follow-up once queued behind other work) left
    /// Translation On for good. Settled inside each change, a press and a Stop in a row leave everything as it was.
    #[test]
    fn a_quick_stop_leaves_nothing_on() {
        let mut m = CameraTranslate::default();
        let off = settings(false, false);
        let (on, _) = change(&mut m, &off, |s| s.camera = true);
        let (stopped, _) = change(&mut m, &on, |s| s.camera = false);
        let (on2, _) = change(&mut m, &stopped, |s| s.camera = true);
        let (stopped2, _) = change(&mut m, &on2, |s| s.camera = false);
        assert_eq!(stopped2, off);
    }

    /// The page's Translation switch turned off while the camera translates: the tile stops too, in that change, and stays stopped.
    #[test]
    fn the_page_switch_off_stops_the_tile() {
        let mut m = CameraTranslate::default();
        let (on, _) = change(&mut m, &settings(false, false), |s| s.camera = true);
        let (after, step) = change(&mut m, &on, |s| s.enabled = false);
        assert_eq!((after, step), (settings(false, false), Some(Step::Release)), "the camera goes back; Translation stays off");
    }

    /// The page's switch turned off by the same change as the tile (a window's patch of both): it stays off.
    #[test]
    fn a_change_of_both_keeps_the_page_switch() {
        let mut m = CameraTranslate::default();
        let (on, _) = change(&mut m, &settings(true, false), |s| s.camera = true);
        let (after, step) = change(&mut m, &on, |s| {
            s.camera = false;
            s.enabled = false;
        });
        assert_eq!((after, step), (settings(false, false), Some(Step::Release)));
    }

    /// Translation on before the tile: Stop or the camera's close leaves it on (as before the tile); only the camera goes back.
    #[test]
    fn translation_on_before_the_tile_stays_on() {
        let mut m = CameraTranslate::default();
        let on = settings(true, false);
        let (pressed, step) = change(&mut m, &on, |s| s.camera = true);
        assert_eq!((pressed.clone(), step), (settings(true, true), Some(Step::Acquire)));
        assert_eq!(change(&mut m, &pressed, |s| s.camera = false), (on, Some(Step::Release)));
    }

    /// The tile left on by a run that ended without putting things back (killed): at the start the controller turns both off in one change
    /// (it cannot know how Translation was; the tile had turned it on), and nothing opens.
    #[test]
    fn a_tile_left_on_goes_off_at_the_start() {
        let mut m = CameraTranslate::default();
        let start = |s: &mut TranslateSettings| {
            s.camera = false;
            s.enabled = false;
        };
        assert_eq!(change(&mut m, &settings(true, true), start), (settings(false, false), Some(Step::Release)));
    }
}
