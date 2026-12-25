//! A friend alert in the headset (batch 1130 K, `crate::controller::friend_watch`): the world notice's small card
//! (`crate::world_notice`, the same size, ground and place: before the eyes, low and to the right, never over a menu, our
//! panel or SteamVR's dashboard, held back while one is up), with the alert's words on its first line, where they come
//! from under them, and its cross. It fades in and out as the world notice does; nothing on it but the cross is pressed, and
//! its yes ("Invite") on one that asks (a flow of the Automation page, batch 1237).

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

/// The room of "Invite" on a card that asks, left of its cross.
const YES_W: f32 = 88.0;

/// Whether `uv` is on "Invite", when the card asks.
pub fn on_yes(alert: &Alert, uv: [f32; 2]) -> bool {
    let x = uv[0] * CARD.x;
    alert.ask.is_some() && (0.0..=1.0).contains(&uv[1]) && (CARD.x - CLOSE_W - YES_W..CARD.x - CLOSE_W).contains(&x)
}

/// What a let-go at `uv` asks: the cross puts it away (which says no to a question), "Invite" says yes; elsewhere, nothing.
pub fn command(alert: &Alert, uv: [f32; 2]) -> Option<Command> {
    match alert.ask {
        Some(ask) if on_yes(alert, uv) => Some(Command::Answer { ask, yes: true }),
        Some(ask) if on_close(uv) => Some(Command::Answer { ask, yes: false }),
        _ => on_close(uv).then_some(Command::Dismiss { id: alert.id }),
    }
}

/// The words of a question in `room`: all of them, on more and smaller lines rather than cut, so that whom it is about is read
/// before the yes.
fn question(p: &Painter, text: &str, room: f32, s: f32) -> std::sync::Arc<egui::Galley> {
    let laid = |(size, rows): (f32, usize)| {
        let mut job = Txt::new(text, size * s).weight(weight::SEMIBOLD).color(theme::fg()).job(room);
        job.wrap.max_rows = rows;
        p.layout_job(job)
    };
    let ways = [(12.5, 2), (12.0, 3), (11.0, 3), (10.0, 4)];
    ways[..3].iter().map(|w| laid(*w)).find(|g| !g.elided).unwrap_or_else(|| laid(ways[3]))
}

/// The card at `at` (its top left), `s` pixels a unit; `close_lit`: a laser on its cross.
pub fn paint_card(p: &Painter, at: Pos2, s: f32, ground: f32, alert: &Alert, close_lit: bool, yes_lit: bool) {
    let u = |x: f32, y: f32| at + vec2(x, y) * s;
    let card = Rect::from_min_size(at, CARD * s);
    p.rect_filled(card, 16.0 * s, theme::alpha(theme::ink_950(), if close_lit || yes_lit { (ground + 0.14).min(0.96) } else { ground }));
    let close_left = CARD.x - CLOSE_W;
    let words_right = if alert.ask.is_some() { close_left - YES_W } else { close_left };
    if alert.ask.is_some() {
        // A question: the room of the bell is its words'.
        let g = question(p, &alert.text, (words_right - 6.0 - 16.0) * s, s);
        p.galley(u(16.0, CARD.y / 2.0) - vec2(0.0, g.size().y / 2.0), g, theme::fg());
    } else {
        // The bell, then the words: the alert on the first line, where it comes from under it.
        widgets::icon(p, u(14.0 + 8.0, CARD.y / 2.0), icons::BELL, 16.0 * s, theme::accent());
        let left = 14.0 + 16.0 + 12.0;
        let room = (words_right - 6.0 - left) * s;
        let size = crate::mismatch::fitting(p, &alert.text, &[13.5 * s, 13.0 * s, 12.5 * s, 12.0 * s, 11.5 * s], room);
        let mut words = Txt::new(&alert.text, size).weight(weight::SEMIBOLD).color(theme::fg()).job(f32::INFINITY);
        if alert.flow && p.layout_job(words.clone()).size().x > room + 2.0 * s {
            // Several friends at once: what happened is at the end of the words, which take the second line too.
            words = Txt::new(&alert.text, 12.5 * s).weight(weight::SEMIBOLD).color(theme::fg()).job(room);
            words.wrap.max_rows = 2;
            let g = p.layout_job(words);
            p.galley(u(left, CARD.y / 2.0) - vec2(0.0, g.size().y / 2.0), g, theme::fg());
        } else {
            widgets::text_truncated(p, u(left, 24.0), Align2::LEFT_CENTER, &Txt::new(&alert.text, size).weight(weight::SEMIBOLD).color(theme::fg()), room + 2.0 * s);
            widgets::text_truncated(p, u(left, 45.0), Align2::LEFT_CENTER, &Txt::new(tr(if alert.flow { crate::controller::friend_watch::FROM_FLOW } else { FROM }), 11.5 * s).color(theme::fg_3()), room);
        }
    }
    if alert.ask.is_some() {
        let r = Rect::from_min_max(u(words_right + 4.0, CARD.y / 2.0 - 16.0), u(close_left - 10.0, CARD.y / 2.0 + 16.0));
        p.rect_filled(r, r.height() * 0.5, if yes_lit { theme::accent_hover() } else { theme::accent() });
        let word = alert.yes.as_str();
        let size = crate::mismatch::fitting(p, word, &[13.0 * s, 12.0 * s, 11.0 * s, 10.0 * s], r.width() - 12.0 * s);
        widgets::text(p, r.center(), Align2::CENTER_CENTER, &Txt::new(word, size).weight(weight::SEMIBOLD).color(theme::on_accent()));
    }
    let zone = Rect::from_min_max(u(close_left, 0.0), card.max);
    p.line_segment([u(close_left, 17.0), u(close_left, CARD.y - 17.0)], egui::Stroke::new(1.0 * s, theme::white(0.12)));
    if close_lit {
        p.circle_filled(zone.center(), 15.0 * s, theme::white(0.16));
    }
    widgets::icon(p, zone.center(), icons::X, 15.0 * s, if close_lit { theme::fg() } else { theme::fg_2() });
}

/// The headset's picture (the world notice's size, [`crate::world_notice::VR_PX`]).
pub fn paint_vr(p: &Painter, alert: &Alert, close_lit: bool, yes_lit: bool) {
    paint_card(p, pos2(0.0, 0.0), VR_S, GROUND, alert, close_lit, yes_lit);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alert(until_ms: u64) -> Alert {
        Alert { id: 3, friend: "usr_kira".into(), text: "Kira is in blue (Join me)".into(), until_ms, for_ms: 10_000, flow: false, ask: None, yes: String::new() }
    }

    #[test]
    fn only_its_cross_is_pressed_and_it_fades_as_the_world_notice() {
        let a = alert(20_000);
        assert_eq!(command(&a, [0.95, 0.5]), Some(Command::Dismiss { id: 3 }));
        assert_eq!(command(&a, [0.3, 0.5]), None, "the words do nothing");
        let asks = Alert { flow: true, ask: Some(9), yes: "Invite".into(), ..a.clone() };
        assert_eq!(command(&asks, [0.95, 0.5]), Some(Command::Answer { ask: 9, yes: false }), "its cross says no");
        assert_eq!(command(&asks, [1.0 - (CLOSE_W + 40.0) / CARD.x, 0.5]), Some(Command::Answer { ask: 9, yes: true }));
        assert_eq!(command(&asks, [0.3, 0.5]), None, "the words of a question do nothing");
        assert_eq!(command(&a, [1.0 - (CLOSE_W + 40.0) / CARD.x, 0.5]), None, "an alert that asks nothing has no Invite");
        assert_eq!(opacity(&a, 10_000), 0.0, "it comes");
        assert_eq!(opacity(&a, 15_000), 1.0);
        assert_eq!(opacity(&a, 20_000), 0.0, "and goes");
        for language in orbiters_i18n::Language::TRANSLATED {
            assert_ne!(orbiters_i18n::in_language(language, || tr(FROM).to_string()), FROM, "{language:?}");
        }
    }

    /// Whom a question is about is read before the yes, in every language, and it stays on the card.
    #[test]
    fn a_question_is_shown_whole() {
        use orbiters_n4n0_core::automations::Person;
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let mut output = ctx.run_ui(Default::default(), |ui| {
            for language in orbiters_i18n::Language::ALL {
                for name in ["Pixel Fox", "Wandering Moss42", "WWWWWWWWWWWWWWW"] {
                    orbiters_i18n::in_language(language, || {
                        let text = orbiters_i18n::tr!("ChatGPT asks: {question}", question = crate::controller::flows::asks(&[Person::new("usr_a", name)]));
                        let g = question(ui.painter(), &text, (CARD.x - CLOSE_W - YES_W - 22.0) * VR_S, VR_S);
                        assert!(!g.elided && g.size().y <= (CARD.y - 6.0) * VR_S, "{language:?}: {text} ({:?})", g.size());
                    });
                }
            }
        });
        output.textures_delta.clear();
    }
}
