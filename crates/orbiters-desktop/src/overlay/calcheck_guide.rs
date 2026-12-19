//! The calibration check's guide in the headset (batch 1227): while a recording runs, a card under the view says which of the seven
//! motions to do now, how fast, and for how long ([`crate::calcheck::motions`]); each change of step is written to the recording, so
//! the scorer judges each motion apart. Gone when the recording ends.

use crate::calcheck::motions::{self, Motion};
use crate::overlay::{Canvas, Presenter};
use orbiters_i18n::tr;
use orbiters_openvr::{self as vr, overlay_flag, Matrix34};

/// The card's pixels and size: 60 cm wide at 1.1 m, under the middle of the view, turned up towards the eyes.
const PX: [u32; 2] = [960, 300];
const CARD_M: f32 = 0.6;
/// Above our menus, under the quit veil.
const ORDER: u32 = 900;

fn under_the_view() -> Matrix34 {
    // 25 cm under the eyes' line at 1.05 m, tilted 13 degrees up to face them.
    let (s, c) = 13f32.to_radians().sin_cos();
    Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, c, -s, -0.25], [0.0, s, c, -1.05]] }
}

/// What the card says: the step's motion and speed, its number of the seven, the seconds left in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Said {
    pub motion: Motion,
    pub fast: bool,
    pub seconds_left: u32,
}

impl Said {
    pub fn at(elapsed: f32) -> Self {
        let (motion, fast, left) = motions::step_at(elapsed);
        Self { motion, fast, seconds_left: left.ceil().max(0.0) as u32 }
    }
}

/// The card painted.
pub fn paint(ui: &mut egui::Ui, rect: egui::Rect, said: &Said) {
    use egui::{pos2, Align2};
    use orbiters_ui::theme::{self, Txt};
    use orbiters_ui::widgets;
    let p = ui.painter().clone();
    widgets::frame(&p, rect, 32.0, theme::ink_950());
    let left = rect.left() + 44.0;
    let right = rect.right() - 44.0;
    // The step and the seconds left on one line, small; then the motion and its speed; then what to do.
    let step = if said.motion == Motion::Ready {
        tr("Calibration check").to_string()
    } else {
        orbiters_i18n::tr!("Calibration check · {n} of 7", n = said.motion as u8)
    };
    widgets::text(&p, pos2(left, rect.top() + 46.0), Align2::LEFT_CENTER, &Txt::new(step, 24.0).color(theme::fg_3()));
    widgets::text(&p, pos2(right, rect.top() + 46.0), Align2::RIGHT_CENTER, &Txt::new(orbiters_i18n::tr!("{s} s", s = said.seconds_left), 24.0).color(theme::fg_3()));
    let title = if said.motion == Motion::Ready {
        said.motion.name().to_string()
    } else {
        let speed = if said.fast { tr("Fast") } else { tr("Slowly") };
        format!("{} · {speed}", said.motion.name())
    };
    let font = egui::FontId::proportional(40.0);
    let title = p.layout(title, font, if said.fast { theme::accent() } else { theme::fg() }, right - left);
    p.galley(pos2(left, rect.top() + 78.0), title.clone(), theme::fg());
    let y = rect.top() + 78.0 + title.size().y + 14.0;
    let galley = p.layout(said.motion.line().to_string(), egui::FontId::proportional(28.0), theme::fg_2(), right - left);
    p.galley(pos2(left, y), galley, theme::fg_2());
    // Where the two minutes are: each motion slowly then fast, the ones done dim, the one now in the accent.
    let steps = Motion::SEVEN.len() * 2;
    let now = (said.motion != Motion::Ready).then(|| (said.motion as usize - 1) * 2 + usize::from(said.fast));
    let gap = 6.0;
    let width = (right - left - gap * (steps - 1) as f32) / steps as f32;
    for k in 0..steps {
        let x = left + k as f32 * (width + gap);
        let bar = egui::Rect::from_min_size(pos2(x, rect.bottom() - 36.0), egui::vec2(width, 6.0));
        let colour = match now {
            Some(n) if k == n => theme::accent(),
            Some(n) if k < n => theme::alpha(theme::fg(), 0.45),
            _ => theme::alpha(theme::fg(), 0.12),
        };
        p.rect_filled(bar, 3.0, colour);
    }
}

struct Made {
    card: vr::OverlayHandle,
    canvas: Canvas,
    presented: crate::overlay::presented::Presented,
    said: Option<Said>,
}

/// The guide's card, made at a recording's start and given back at its end.
#[derive(Default)]
pub struct Guide {
    made: Option<Made>,
    refused: bool,
}

impl Guide {
    /// Each turn: `elapsed` seconds into the recording that runs (none: no recording, nothing shown).
    pub(in crate::overlay) fn turn(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, elapsed: Option<f32>, time: f64) {
        let Some(elapsed) = elapsed else {
            self.refused = false;
            if let Some(made) = self.made.take() {
                let _ = overlay.destroy(made.card);
                presenter.forget(made.card);
            }
            return;
        };
        if self.made.is_none() && !self.refused {
            match crate::overlay::slots::create(overlay, &format!("{}.calibration-guide", crate::overlay::KEY), "Orbiters calibration check") { // i18n: not shown (a name for SteamVR)
                Ok(card) => {
                    let _ = overlay.set_width_in_meters(card, CARD_M);
                    let _ = overlay.set_sort_order(card, ORDER);
                    let _ = overlay.set_flag(card, overlay_flag::IS_PREMULTIPLIED, true);
                    let _ = overlay.set_transform_device_relative(card, 0, &under_the_view());
                    self.made = Some(Made { card, canvas: Canvas::new(PX[0], PX[1]), presented: Default::default(), said: None });
                }
                Err(code) => {
                    self.refused = true;
                    crate::overlay::vr_log::line(&format!("calibration check: SteamVR would not make the guide's card ({code})")); // i18n: not shown (a log's line)
                }
            }
        }
        let Some(made) = self.made.as_mut() else { return };
        let said = Said::at(elapsed);
        if made.said == Some(said) {
            return;
        }
        let step_changed = made.said.is_none_or(|s| (s.motion, s.fast) != (said.motion, said.fast));
        if step_changed {
            crate::calcheck::push(crate::calcheck::Rec::Step { t: crate::calcheck::now(), motion: said.motion as u8, fast: said.fast });
        }
        let first = made.said.is_none();
        made.said = Some(said);
        let size = egui::vec2(PX[0] as f32, PX[1] as f32);
        made.canvas.paint_ui(time, |ui| paint(ui, egui::Rect::from_min_size(egui::pos2(0.0, 0.0), size), &said));
        let damage = made.canvas.damage();
        let card = made.card;
        made.presented.hand_over(damage, std::time::Instant::now(), |r| presenter.show_part(overlay, card, made.canvas.pixels(), PX[0], PX[1], r));
        if first {
            let _ = overlay.show(card);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_i18n::{in_language, Language};

    /// Every motion's name and line, the speeds and the card's own words are said in each language (nothing left in English).
    #[test]
    fn the_guide_says_everything_in_each_language() {
        let english: Vec<String> = [Motion::Ready].into_iter().chain(Motion::SEVEN).flat_map(|m| [m.name().to_string(), m.line().to_string()]).chain([tr("Fast").to_string(), tr("Slowly").to_string(), tr("Calibration check").to_string()]).collect();
        for language in Language::TRANSLATED {
            in_language(language, || {
                let said: Vec<String> = [Motion::Ready].into_iter().chain(Motion::SEVEN).flat_map(|m| [m.name().to_string(), m.line().to_string()]).chain([tr("Fast").to_string(), tr("Slowly").to_string(), tr("Calibration check").to_string()]).collect();
                for (e, s) in english.iter().zip(&said) {
                    assert_ne!(e, s, "{e} in {language:?}");
                }
                assert!(!orbiters_i18n::tr!("Calibration check · {n} of 7", n = 3).contains("Calibration check"));
            });
        }
    }

    /// The card changes only when its step or its seconds do: one paint a second at most.
    #[test]
    fn the_card_repaints_once_a_second() {
        assert_eq!(Said::at(10.2), Said::at(10.9));
        assert_ne!(Said::at(10.2), Said::at(11.2));
        assert_eq!(Said::at(0.5).motion, Motion::Ready);
        assert_eq!(Said::at(8.5), Said { motion: Motion::WristRoll, fast: false, seconds_left: 8 });
        assert_eq!(Said::at(16.5).fast, true);
    }

    /// The card as the headset shows it, over a mid grey, in English, French and Japanese: `CALCHECK_SHOTS=<folder>`.
    #[test]
    #[ignore]
    fn guide_card_pictures() {
        let dir = std::path::PathBuf::from(std::env::var("CALCHECK_SHOTS").expect("CALCHECK_SHOTS"));
        std::fs::create_dir_all(&dir).unwrap();
        for (language, tag) in [(Language::En, "en"), (Language::Fr, "fr"), (Language::Ja, "ja")] {
            in_language(language, || {
                for (name, elapsed) in [("ready", 3.0), ("roll-slow", 9.0), ("orbit-fast", 50.0), ("stick-slow", 74.0)] {
                    let said = Said::at(elapsed);
                    let mut canvas = Canvas::new(PX[0], PX[1]);
                    let size = egui::vec2(PX[0] as f32, PX[1] as f32);
                    canvas.paint_ui(0.0, |ui| paint(ui, egui::Rect::from_min_size(egui::pos2(0.0, 0.0), size), &said));
                    // Premultiplied over a mid grey, as over a world.
                    let out: Vec<u8> = canvas.pixels().chunks(4).flat_map(|p| {
                        let a = p[3] as f32 / 255.0;
                        [0, 1, 2].map(|k| (p[k] as f32 + [90.0, 100.0, 112.0][k] * (1.0 - a)).min(255.0) as u8).into_iter().chain([255])
                    }).collect();
                    image::save_buffer(dir.join(format!("guide-{name}-{tag}.png")), &out, PX[0], PX[1], image::ColorType::Rgba8).unwrap();
                }
            });
        }
    }
}
