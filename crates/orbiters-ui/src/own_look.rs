//! Orbiters - N4N0's own look: what a new install shows before the person chooses anything in Settings, Appearance (the
//! owner's choice of 2026-12-08: Nunito over Pattern waves in the accent's green, Orbiters' own colours). The app's settings
//! start from it (`orbiters_core::appearance`'s defaults: a test of orbiters-desktop holds them to it) and the setup draws in
//! it, so the first window a person sees of N4N0 already looks as the app will.

use crate::background::{Backdrop, Scene};
use crate::look::{Look, Tokens};
use crate::{faces, theme};
use egui::Color32;

/// Its font, a bundled one ([`faces::BUNDLED`]).
pub const FONT: &str = "nunito";
/// Its colours: Orbiters' own, green accent on zinc.
pub const LOOK: Look = Look::ORBITERS;
/// Its background, drawn in the accent's colours ([`Backdrop::in_accent`]).
pub const SCENE: Scene = Scene::PatternWaves;
/// Its background moves, but not while VRChat or SteamVR runs.
pub const ANIMATE: bool = true;
pub const ANIMATE_WHILE_PLAYING: bool = false;

/// Its background.
pub fn backdrop() -> Backdrop {
    Backdrop::in_accent(SCENE, LOOK.accent)
}

/// The veil its words need over its background, and the brightest they then lie on ([`Backdrop::under`]).
pub fn under() -> (f32, Color32) {
    backdrop().under(&Tokens::of(&LOOK))
}

/// This process draws in it from now on: its colours, made for lying on its background, and its font. Before
/// [`crate::install`] of a context, or followed by [`crate::follow`] in it.
pub fn take() {
    theme::set_look_over(&LOOK, Some(under().1));
    faces::choose(FONT, || {});
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_font_is_one_the_app_brings_and_its_words_are_readable_over_its_background() {
        assert_eq!(faces::in_face(FONT, faces::key), FONT, "a bundled font, loaded");
        let (veil, ground) = under();
        assert!((0.0..0.9).contains(&veil), "{veil}");
        let t = Tokens::of(&LOOK).over(ground);
        for text in [t.fg, t.fg_2, t.fg_3, t.accent] {
            assert!(crate::look::contrast(text, ground) >= crate::look::AA - 0.02, "{text:?} on {ground:?}");
        }
        // What is written on its primary buttons stays readable on the accent as it is over the background.
        assert!(crate::look::contrast(t.on_accent, t.accent) >= crate::look::AA);
        assert_eq!(backdrop().primary, crate::theme::base::ACCENT);
    }
}
