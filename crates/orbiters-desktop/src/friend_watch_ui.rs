//! A friend alert in the headset (batch 1130 K, `crate::controller::friend_watch`): the world notice's small card
//! (`crate::world_notice`, the same size, ground and place: before the eyes, low and to the right, never over a menu, our
//! panel or SteamVR's dashboard, held back while one is up), with the alert's words on its first line, where they come
//! from under them, and its cross. It fades in and out as the world notice does; nothing on it but the cross is pressed.

use crate::controller::friend_watch::{Alert, Command};
use crate::world_notice::{CARD, CLOSE_W, FADE_IN_MS, FADE_OUT_MS, GROUND, VR_S};
use egui::{pos2, vec2, Align2, Painter, Pos2, Rect};
use orbiters_i18n::{mark, tr};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets;

/// What it says under the alert.
pub const FROM: &str = mark("Friend alert · N4N0");

/// How much of it shows at `now_ms`: in after it came, out over the end of its time.
pub fn opacity(alert: &Alert, now_ms: u64) -> f32 {
    let came = alert.until_ms.saturating_sub(alert.for_ms);
    let since = now_ms.saturating_sub(came) as f32 / FADE_IN_MS as f32;
    let left = alert.until_ms.saturating_sub(now_ms) as f32 / FADE_OUT_MS as f32;
    since.min(left).clamp(0.0, 1.0)
}

/// Whether `uv` (0 to 1 from the card's top left) is on its cross.
pub fn on_close(uv: [f32; 2]) -> bool {
    (0.0..=1.0).contains(&uv[1]) && uv[0] * CARD.x >= CARD.x - CLOSE_W && uv[0] <= 1.0
}

/// What a let-go at `uv` asks: the cross puts it away; elsewhere, nothing.
pub fn command(alert: &Alert, uv: [f32; 2]) -> Option<Command> {
    on_close(uv).then_some(Command::Dismiss { id: alert.id })
}

/// The card at `at` (its top left), `s` pixels a unit; `close_lit`: a laser on its cross.
pub fn paint_card(p: &Painter, at: Pos2, s: f32, ground: f32, alert: &Alert, close_lit: bool) {
    let u = |x: f32, y: f32| at + vec2(x, y) * s;
    let card = Rect::from_min_size(at, CARD * s);
    p.rect_filled(card, 16.0 * s, theme::alpha(theme::ink_950(), if close_lit { (ground + 0.14).min(0.96) } else { ground }));
    let close_left = CARD.x - CLOSE_W;
    // The bell, then the words: the alert on the first line, where it comes from under it.
    widgets::icon(p, u(14.0 + 8.0, CARD.y / 2.0), icons::BELL, 16.0 * s, theme::accent());
    let left = 14.0 + 16.0 + 12.0;
    let room = (close_left - 6.0 - left) * s;
    let size = crate::mismatch::fitting(p, &alert.text, &[13.5 * s, 13.0 * s, 12.5 * s, 12.0 * s, 11.5 * s], room);
    widgets::text_truncated(p, u(left, 24.0), Align2::LEFT_CENTER, &Txt::new(&alert.text, size).weight(weight::SEMIBOLD).color(theme::fg()), room + 2.0 * s);
    widgets::text_truncated(p, u(left, 45.0), Align2::LEFT_CENTER, &Txt::new(tr(FROM), 11.5 * s).color(theme::fg_3()), room);
    let zone = Rect::from_min_max(u(close_left, 0.0), card.max);
    p.line_segment([u(close_left, 17.0), u(close_left, CARD.y - 17.0)], egui::Stroke::new(1.0 * s, theme::white(0.12)));
    if close_lit {
        p.circle_filled(zone.center(), 15.0 * s, theme::white(0.16));
    }
    widgets::icon(p, zone.center(), icons::X, 15.0 * s, if close_lit { theme::fg() } else { theme::fg_2() });
}

/// The headset's picture (the world notice's size, [`crate::world_notice::VR_PX`]).
pub fn paint_vr(p: &Painter, alert: &Alert, close_lit: bool) {
    paint_card(p, pos2(0.0, 0.0), VR_S, GROUND, alert, close_lit);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alert(until_ms: u64) -> Alert {
        Alert { id: 3, friend: "usr_kira".into(), text: "Kira is in blue (Join me)".into(), until_ms, for_ms: 10_000 }
    }

    #[test]
    fn only_its_cross_is_pressed_and_it_fades_as_the_world_notice() {
        let a = alert(20_000);
        assert_eq!(command(&a, [0.95, 0.5]), Some(Command::Dismiss { id: 3 }));
        assert_eq!(command(&a, [0.3, 0.5]), None, "the words do nothing");
        assert_eq!(opacity(&a, 10_000), 0.0, "it comes");
        assert_eq!(opacity(&a, 15_000), 1.0);
        assert_eq!(opacity(&a, 20_000), 0.0, "and goes");
        for language in orbiters_i18n::Language::TRANSLATED {
            assert_ne!(orbiters_i18n::in_language(language, || tr(FROM).to_string()), FROM, "{language:?}");
        }
    }
}
