//! That N4N0 hears the person all along, for a flow that waits for what they say (batch 1239): where they look, in the headset and over
//! VRChat's window, as long as the microphone is open for it. It says so in words for a moment when it begins, then stays as a small microphone
//! at the edge of the view: quiet enough to live with, there whenever they wonder. It is not the chip of a sentence said to N4N0
//! ([`super::voice_chip`]), which stands nearer and moves.

use orbiters_i18n::tr;
use std::time::{Duration, Instant};

/// How long the words stay.
const WORDS_FOR: Duration = Duration::from_secs(4);
/// It stopped for less than this (a mute, a microphone changed): the words were read already.
const AGAIN: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Words,
    Mark,
}

impl Form {
    /// Its size, in points.
    pub fn size(self) -> egui::Vec2 {
        match self {
            Form::Words => egui::vec2(330.0, 40.0),
            Form::Mark => egui::vec2(26.0, 26.0),
        }
    }
}

#[derive(Default)]
pub struct Driver {
    on: bool,
    /// The words go then.
    until: Option<Instant>,
    ended: Option<Instant>,
}

impl Driver {
    pub fn step(&mut self, on: bool, now: Instant) -> Option<Form> {
        if on && !self.on && self.ended.is_none_or(|at| now.duration_since(at) >= AGAIN) {
            self.until = Some(now + WORDS_FOR);
        }
        if !on && self.on {
            self.ended = Some(now);
        }
        self.on = on;
        on.then(|| if self.until.is_some_and(|t| now < t) { Form::Words } else { Form::Mark })
    }
}

/// Paints it into `rect`, all of its picture.
pub fn paint(p: &egui::Painter, rect: egui::Rect, form: Form) {
    use egui::{pos2, Align2};
    use orbiters_ui::theme::{self, Txt};
    use orbiters_ui::{icons, widgets};
    let h = rect.height();
    match form {
        Form::Mark => {
            p.rect_filled(rect, h / 2.0, theme::alpha(theme::ink_950(), 0.55));
            widgets::icon(p, rect.center(), icons::MICROPHONE, h * 0.6, theme::accent());
        }
        Form::Words => {
            let (words, before, after) = (tr("N4N0 listens to your microphone"), h * 0.95, h * 0.5);
            let most = rect.width() - before - after;
            // One line, smaller where a language's words are longer, and the chip is as wide as they are.
            let natural = p.layout_job(Txt::new(words, h * 0.38).job(f32::INFINITY)).size().x;
            let small = (most / natural).clamp(0.6, 1.0);
            let wide = (natural * small).min(most) + 1.0;
            let chip = egui::Rect::from_center_size(rect.center(), egui::vec2(before + wide + after, h));
            p.rect_filled(chip, h / 2.0, theme::alpha(theme::ink_950(), 0.86));
            widgets::icon(p, pos2(chip.left() + h * 0.55, chip.center().y), icons::MICROPHONE, h * 0.5, theme::accent());
            widgets::text_truncated(p, pos2(chip.left() + before, chip.center().y), Align2::LEFT_CENTER, &Txt::new(words, h * 0.38 * small).color(theme::fg()), wide);
        }
    }
}

pub use host::EarMark;

mod host {
    use super::*;
    use crate::overlay::{presented::Presented, slots, Canvas, Presenter, KEY};
    use crate::state::Snapshot;
    use orbiters_openvr::{self as vr, overlay_flag, Matrix34};

    const AT: f32 = 1.0;
    /// Beside the listening chip, under the quit card.
    const ORDER: u32 = 898;
    /// Pixels to a point.
    const SHARP: f32 = 2.0;

    /// Its width at 1 m and how far above the middle of the view: the words over the chip of a sentence, the mark at 20°, where nothing is read.
    fn place(form: Form) -> (f32, f32) {
        match form {
            Form::Words => (0.26, 0.29),
            Form::Mark => (0.018, 0.36),
        }
    }

    struct Made {
        handle: vr::OverlayHandle,
        /// What it shows, in which language.
        painted: Option<(Form, orbiters_i18n::Language)>,
        shown: bool,
    }

    /// In SteamVR: made the first time a flow listens.
    #[derive(Default)]
    pub struct EarMark {
        driver: Driver,
        made: Option<Made>,
        refused: bool,
    }

    impl EarMark {
        /// One turn of the overlay's loop: nothing is painted but when it changes.
        pub(in crate::overlay) fn update(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, snap: &Snapshot) {
            let Some(form) = self.driver.step(crate::senses_view::listens(snap), Instant::now()) else {
                if let Some(made) = self.made.as_mut().filter(|m| m.shown) {
                    made.shown = false;
                    let _ = overlay.hide(made.handle);
                }
                return;
            };
            if self.made.is_none() && !self.refused {
                match slots::create(overlay, &format!("{KEY}.ear-mark"), "N4N0 microphone") { // i18n: not shown (a name for SteamVR)
                    Ok(handle) => {
                        let _ = overlay.set_sort_order(handle, ORDER);
                        let _ = overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, true);
                        self.made = Some(Made { handle, painted: None, shown: false });
                    }
                    Err(code) => {
                        self.refused = true;
                        crate::overlay::vr_log::line(&format!("ear mark: SteamVR would not make its overlay ({code})")); // i18n: not shown (a log's line)
                    }
                }
            }
            let Some(made) = self.made.as_mut() else { return };
            let look = (form, orbiters_i18n::language());
            if made.painted != Some(look) {
                made.painted = Some(look);
                let size = form.size() * SHARP;
                let (w, h) = (size.x as u32, size.y as u32);
                // A picture that changes twice: its canvas is not kept.
                let mut canvas = Canvas::new(w, h);
                canvas.paint_ui(0.0, |ui| paint(ui.painter(), egui::Rect::from_min_size(egui::Pos2::ZERO, size).shrink(1.0), form));
                let damage = canvas.damage();
                Presented::default().hand_over(damage, Instant::now(), |r| presenter.show_part(overlay, made.handle, canvas.pixels(), w, h, r));
                let (wide, up) = place(form);
                let _ = overlay.set_width_in_meters(made.handle, wide);
                let _ = overlay.set_transform_device_relative(made.handle, 0, &Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, up], [0.0, 0.0, 1.0, -AT]] });
            }
            if !made.shown {
                made.shown = true;
                let _ = overlay.show(made.handle);
            }
        }

        /// The overlay ends.
        pub fn destroy(&mut self, overlay: &vr::Overlay) {
            if let Some(made) = self.made.take() {
                let _ = overlay.destroy(made.handle);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_it_in_words_once_then_stays_small_and_goes_with_the_microphone() {
        let (mut d, t) = (Driver::default(), Instant::now());
        let after = |s: u64| t + Duration::from_secs(s);
        assert_eq!(d.step(false, t), None);
        assert_eq!(d.step(true, t), Some(Form::Words));
        assert_eq!(d.step(true, after(5)), Some(Form::Mark));
        // Muted a while.
        assert_eq!(d.step(false, after(60)), None);
        assert_eq!(d.step(true, after(90)), Some(Form::Mark));
        assert_eq!(d.step(false, after(100)), None);
        assert_eq!(d.step(true, after(100) + AGAIN), Some(Form::Words));
    }

    /// Its two forms over a made-up world, for a person to check, in `ORBITERS_VOICE_SHOTS` when it is given.
    #[test]
    fn both_forms_are_painted_in_every_language() {
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::set_language_here(language);
            for form in [Form::Words, Form::Mark] {
                let size = form.size() * 2.0;
                let (w, h) = (size.x as u32, size.y as u32);
                let mut canvas = crate::overlay::Canvas::new(w, h);
                let pixels = canvas.paint_ui(0.0, |ui| paint(ui.painter(), egui::Rect::from_min_size(egui::Pos2::ZERO, size).shrink(1.0), form)).to_vec();
                assert!(pixels.chunks(4).any(|px| px[3] > 0));
                if let Some(dir) = std::env::var_os("ORBITERS_VOICE_SHOTS") {
                    std::fs::create_dir_all(&dir).unwrap();
                    crate::overlay::menu_pages::write_png(&std::path::Path::new(&dir).join(format!("ear-{form:?}-{language:?}.png")), w, h, &pixels).unwrap();
                }
            }
        }
    }
}
