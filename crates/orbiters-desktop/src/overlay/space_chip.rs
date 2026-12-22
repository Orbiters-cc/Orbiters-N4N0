//! What a space drag that could not move the room says (batch 1233): the hands press and pull, every menu is closed, and
//! without a word a person would take the gesture for a wrong one. A small chip held to the headset, as the one that says N4N0
//! listens ([`super::voice_chip`]) and a little under it: what is the matter, what to do, then nothing.

use crate::overlay::{Canvas, Presenter, KEY};
use crate::vr_space::Stuck;
use orbiters_openvr::{self as vr, overlay_flag, Matrix34};

/// Its pixels and its place: 30 cm wide at 1 m, 6° above the middle of the view.
const PX: [u32; 2] = [840, 150];
const WIDTH_M: f32 = 0.30;
const AT: f32 = 1.0;
const UP: f32 = 0.11;
/// Beside the listening chip, under the quit card.
const ORDER: u32 = 899;

pub fn paint(ui: &mut egui::Ui, rect: egui::Rect, stuck: Stuck) {
    use egui::{pos2, Align2};
    use orbiters_ui::theme::{self, weight, Txt};
    use orbiters_ui::widgets;
    let p = ui.painter().clone();
    let h = rect.height();
    let (what, how) = stuck.words();
    p.add(egui::Shape::mesh(widgets::squircle_mesh_fast(rect, theme::squircle(h * 0.34), theme::alpha(theme::ink_950(), 0.9), 1.0)));
    widgets::icon(&p, pos2(rect.left() + h * 0.46, rect.center().y), orbiters_ui::icons::WARNING, h * 0.36, theme::WARN);
    let x = rect.left() + h * 0.84;
    let wide = rect.right() - x - h * 0.26;
    // One line each, smaller where a language's words are longer.
    let line = |y: f32, words: &str, size: f32, bold: bool, color| {
        let made = |size: f32| if bold { Txt::new(words, size).weight(weight::SEMIBOLD).color(color) } else { Txt::new(words, size).color(color) };
        let natural = p.layout_job(made(size).job(f32::INFINITY)).size().x;
        widgets::text_truncated(&p, pos2(x, y), Align2::LEFT_CENTER, &made(size * (wide / natural).clamp(0.6, 1.0)), wide);
    };
    line(rect.top() + h * 0.34, what, h * 0.25, true, theme::fg());
    line(rect.top() + h * 0.67, how, h * 0.21, false, theme::fg_3());
}

struct Made {
    handle: vr::OverlayHandle,
    canvas: Canvas,
    presented: super::presented::Presented,
    painted: Option<(Stuck, orbiters_i18n::Language)>,
    shown: bool,
}

/// In SteamVR: made the first time there is something to say.
#[derive(Default)]
pub struct SpaceChip {
    made: Option<Made>,
    refused: bool,
}

impl SpaceChip {
    fn make(overlay: &vr::Overlay) -> Result<Made, i32> {
        let handle = super::slots::create(overlay, &format!("{KEY}.space-chip"), "N4N0 space drag")?; // i18n: not shown (a name for SteamVR)
        let _ = overlay.set_width_in_meters(handle, WIDTH_M);
        let _ = overlay.set_sort_order(handle, ORDER);
        let _ = overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, true);
        let _ = overlay.set_transform_device_relative(handle, 0, &Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, UP], [0.0, 0.0, 1.0, -AT]] });
        Ok(Made { handle, canvas: Canvas::new(PX[0], PX[1]), presented: Default::default(), painted: None, shown: false })
    }

    pub(in crate::overlay) fn update(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, stuck: Option<Stuck>, time: f64) {
        let Some(stuck) = stuck else {
            if let Some(made) = self.made.as_mut().filter(|m| m.shown) {
                made.shown = false;
                let _ = overlay.hide(made.handle);
            }
            return;
        };
        if self.made.is_none() && !self.refused {
            match Self::make(overlay) {
                Ok(made) => self.made = Some(made),
                Err(code) => {
                    self.refused = true;
                    super::vr_log::line(&format!("space chip: SteamVR would not make its overlay ({code})")); // i18n: not shown (a log's line)
                }
            }
        }
        let Some(made) = self.made.as_mut() else { return };
        let is = (stuck, orbiters_i18n::language());
        if made.painted != Some(is) {
            made.painted = Some(is);
            let size = egui::vec2(PX[0] as f32, PX[1] as f32);
            made.canvas.paint_ui(time, |ui| paint(ui, egui::Rect::from_min_size(egui::pos2(0.0, 0.0), size).shrink(4.0), stuck));
            let damage = made.canvas.damage();
            made.presented.hand_over(damage, std::time::Instant::now(), |r| presenter.show_part(overlay, made.handle, made.canvas.pixels(), PX[0], PX[1], r));
        }
        if !made.shown {
            made.shown = true;
            let _ = overlay.show(made.handle);
        }
    }

    pub fn destroy(&mut self, overlay: &vr::Overlay) {
        if let Some(made) = self.made.take() {
            let _ = overlay.destroy(made.handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Written to `ORBITERS_SPACE_CHIP_SHOTS` too when it is set, for a person to look at.
    #[test]
    fn says_it_in_every_language() {
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::set_language_here(language);
            for stuck in [Stuck::Refused, Stuck::Far] {
                let mut canvas = Canvas::new(PX[0], PX[1]);
                let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(PX[0] as f32, PX[1] as f32)).shrink(4.0);
                for k in 0..3 {
                    canvas.paint_ui(k as f64 * 0.1, |ui| paint(ui, rect, stuck));
                }
                assert!(canvas.pixels().chunks(4).any(|px| px[3] > 0), "{language:?} {stuck:?}");
                if let Ok(dir) = std::env::var("ORBITERS_SPACE_CHIP_SHOTS") {
                    crate::overlay::menu_pages::write_png(&std::path::Path::new(&dir).join(format!("chip-{stuck:?}-{language:?}.png")), PX[0], PX[1], canvas.pixels()).unwrap();
                }
            }
        }
    }
}
