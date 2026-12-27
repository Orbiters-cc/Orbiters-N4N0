//! The one line that says a video records the person's microphone, before it is listened to for the first time (batch 1246), with its Turn off
//! beside it: the same under the desktop's recording badge and under the headset's capsule.
//! [`crate::controller::Controller::video_indicator`] opens the microphone once it has been on the screen.

use egui::{pos2, vec2, Align2, Color32, Painter, Rect};
use orbiters_ui::theme::{self, weight};

const WORDS: &str = orbiters_i18n::mark("Your microphone will be recorded in your videos from now on.");

/// Its Turn off, at the right end of `row`.
pub fn button(row: Rect) -> Rect {
    let size = vec2(row.width() * 0.29, row.height() * 0.44);
    Rect::from_center_size(pos2(row.right() - row.width() * 0.04 - size.x / 2.0, row.center().y), size)
}

/// The words in `ink`, as large as fit from `size` down, and the button.
pub fn paint(p: &Painter, row: Rect, size: f32, ink: Color32) {
    use super::orbit::panels::{fit, look, share_here::wrapped};
    let chip = button(row);
    let left = row.left() + row.width() * 0.055;
    let words = wrapped(p, orbiters_i18n::tr(WORDS), size, weight::SEMIBOLD, chip.left() - left - row.width() * 0.03, row.height() * 0.9, size * 0.6, ink);
    p.galley(pos2(left, row.center().y - words.size().y / 2.0), words, ink);
    p.rect_filled(chip, chip.height() / 2.0, theme::alpha(ink, 0.2));
    let font = look::font(size * 0.93, weight::BOLD);
    p.text(chip.center(), Align2::CENTER_CENTER, fit(p, orbiters_i18n::tr("Turn off"), &font, chip.width() - size), font, ink);
}
