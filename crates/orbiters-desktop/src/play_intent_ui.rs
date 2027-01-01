//! Shared UI painter & controls for "Want to play with you" (batch 1211):
//! - The blooming/glowing button shown for eligible friends (Off / Lit / Fading), used in the desktop Social page,
//!   the desktop user profile modal, and the overlay Social sheet.
//! - The profile-picture tile glow & top-right hover dismiss cross (`×`), shared across desktop and overlay grids.
//! - Cheap to draw: simple layered alpha shapes, zero shader/texture allocations, zero cost when off-screen,
//!   modest repaint cadence (~15 Hz desktop, ~8 Hz overlay) only while visible and `!reduce_motion`.

use egui::{pos2, vec2, Align2, Color32, CursorIcon, FontId, Id, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Ui};
use orbiters_i18n::{mark, tr, tr_ctx};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{icons, paint, widgets};
use std::f32::consts::TAU;
use std::time::Duration;

/// The heading over the friends who want to ("they want to play with you"). The button says it of oneself: [`label`].
pub const SECTION_TITLE: &str = mark("Want to play with you");
pub const STOP_LABEL: &str = mark("Stop wanting to play");
pub const DISMISS_TOOLTIP: &str = mark("Dismiss — they won't be notified");
pub const CLICK_RESET_TOOLTIP: &str = mark("Click to refresh for 7 more days · Right-click to stop");
pub const OFF_TOOLTIP: &str = mark("Let them know you want to play with them (bright for 7 days, then fades over 30 days)");
pub const OVERLAY_LIT_CAPTION: &str = mark("Press to reset to full brightness for 7 days.");
pub const OVERLAY_STOP_CAPTION: &str = mark("Stops showing your active signal.");

/// Modest desktop animation repaint interval (~15 fps) when an active glowing button/tile is visible.
const DESKTOP_ANIM_STEP: Duration = Duration::from_millis(66);
/// Quantized steps for the overlay's modest ~8 Hz animation cycle (24 steps = 3.0 s per loop).
pub const OVERLAY_PHASE_STEPS: u8 = 24;

/// The button's words, said by the one who presses it ("I want to play with you"): another sentence than the heading's in most languages, where
/// German had "They want to play with you" on both (batch 1331).
pub fn label() -> &'static str {
    tr_ctx("button, said of oneself", "Want to play with you")
}

/// What clicking the desktop "Want to play with you" button asked to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonAction {
    None,
    /// Primary click: activate (if off) or reset the 7-day + 30-day timer to full brightness.
    SetOrRefresh,
    /// Secondary stop (right-click context menu or adjacent hover `×` chip).
    Stop,
}

/// Phase in `0.0..1.0` for the gentle moving glow loop (3.0 s period).
pub fn phase_from_clock(clock: f64, reduce_motion: bool) -> f32 {
    if reduce_motion {
        0.22
    } else {
        ((clock / 3.0).rem_euclid(1.0)) as f32
    }
}

/// Phase in `0.0..1.0` from the overlay's quantized `play_phase` (`0..OVERLAY_PHASE_STEPS`).
pub fn phase_from_step(step: u8, reduce_motion: bool) -> f32 {
    if reduce_motion {
        0.22
    } else {
        (step % OVERLAY_PHASE_STEPS) as f32 / OVERLAY_PHASE_STEPS as f32
    }
}

/// Luminous accent color for "Want to play with you" bloom/glow (Orbiters green blended with stardust cyan).
pub fn glow_color(phase: f32) -> Color32 {
    let shift = 0.18 + 0.14 * (phase * TAU).sin();
    theme::mix(theme::accent(), theme::CYAN, shift.clamp(0.0, 0.45))
}

/// Paints the "Want to play with you" pill button in `rect`.
/// - `brightness == 0.0`: quiet Off state
/// - `0.0 < brightness < 1.0`: Fading state (proportional glow + fade)
/// - `brightness >= 1.0`: Lit state (full luminous fill + blooming outer halo + moving light sweep)
#[allow(clippy::too_many_arguments)]
pub fn paint_button(
    p: &Painter,
    rect: Rect,
    brightness: f32,
    phase: f32,
    hovered: bool,
    pressed: bool,
    busy: bool,
    font: FontId,
    icon_size: f32,
) {
    let b = brightness.clamp(0.0, 1.0);
    let r = rect.height() * 0.5;
    let glow = glow_color(phase);
    let breath = 0.88 + 0.12 * (phase * TAU).sin();

    // Soft outer bloom halo (cheap concentric rounded rects; zero shader cost).
    if b > 0.01 {
        let strength = b * breath;
        for (expand, alpha) in [(10.0, 0.06), (6.0, 0.11), (2.5, 0.18)] {
            let halo = rect.expand(expand * (0.65 + 0.35 * b));
            p.rect_filled(halo, halo.height() * 0.5, theme::alpha(glow, alpha * strength));
        }
    }

    // Pill fill: smoothly transitions from quiet dark control -> bright luminous accent.
    let base_off = if pressed {
        theme::ink_700()
    } else if hovered {
        theme::ink_750()
    } else {
        theme::control()
    };
    let lit_fill = if pressed {
        theme::mix(glow, Color32::BLACK, 0.15)
    } else if hovered {
        theme::mix(glow, Color32::WHITE, 0.16)
    } else {
        glow
    };
    let fill = if b <= 0.001 {
        base_off
    } else {
        // Keep fading clearly distinct from Off while visibly dimming smoothly toward it.
        let mix_t = (0.16 + 0.84 * b).clamp(0.0, 1.0);
        theme::mix(base_off, lit_fill, mix_t)
    };
    p.rect_filled(rect, r, fill);

    // Moving luminous glow sweep kept strictly inside the rounded pill silhouette (zero rectangular corner bleed).
    if b > 0.03 {
        let inset_r = (r - 1.5).max(1.0);
        let travel_min = (rect.left() + inset_r).min(rect.center().x);
        let travel_max = (rect.right() - inset_r).max(rect.center().x);
        let span = (travel_max - travel_min).max(0.0);

        // Soft full-pill inner breathing rim highlight.
        p.rect_filled(rect.shrink(1.5), inset_r, theme::alpha(Color32::WHITE, (0.04 + 0.05 * (phase * TAU).sin().abs()) * b));

        // Primary traveling pill-shaped luminous sheen moving smoothly back and forth inside the rounded caps.
        let ping_pong = 0.5 - 0.5 * (phase * TAU).cos();
        let sweep_w = (span * 0.42).clamp(0.0, span);
        let sweep_x = travel_min + ping_pong * (span - sweep_w);
        if sweep_w > 4.0 {
            let band_outer = Rect::from_min_max(pos2(sweep_x - inset_r * 0.55, rect.top() + 1.5), pos2(sweep_x + sweep_w + inset_r * 0.55, rect.bottom() - 1.5))
                .intersect(rect.shrink(1.5));
            p.rect_filled(band_outer, band_outer.height() * 0.5, theme::alpha(Color32::WHITE, 0.14 * b));
            let band_inner = Rect::from_min_max(pos2(sweep_x, rect.top() + 2.5), pos2(sweep_x + sweep_w, rect.bottom() - 2.5))
                .intersect(rect.shrink(2.5));
            p.rect_filled(band_inner, band_inner.height() * 0.5, theme::alpha(Color32::WHITE, 0.18 * b));
        }

        // Subtle second luminous glow gliding smoothly along the pill centerline inside the rounded ends.
        let orb_t = 0.5 + 0.5 * ((phase + 0.35) * TAU).cos();
        let orb_x = travel_min + orb_t * span;
        let orb_rad = (inset_r * 0.88).max(4.0);
        p.circle_filled(pos2(orb_x, rect.center().y), orb_rad, theme::alpha(theme::CYAN, 0.18 * b));
    }

    // Crisp inner border.
    let stroke_color = if b > 0.01 {
        theme::alpha(theme::mix(Color32::WHITE, glow, 0.4), (0.28 + 0.62 * b) * breath)
    } else if hovered {
        theme::white(0.22)
    } else {
        theme::white(0.10)
    };
    p.rect_stroke(rect, r, Stroke::new(if b > 0.01 { 1.4 } else { 1.0 }, stroke_color), StrokeKind::Inside);

    // Foreground text & controller icon: high contrast at every brightness level.
    let ink = if b >= 0.42 {
        theme::on_accent()
    } else if b > 0.01 {
        theme::mix(theme::fg(), Color32::WHITE, 0.4)
    } else if hovered {
        theme::fg()
    } else {
        theme::fg_2()
    };
    let icon_ink = if b >= 0.42 {
        theme::on_accent()
    } else if b > 0.01 {
        theme::mix(glow, Color32::WHITE, 0.35)
    } else if hovered {
        theme::accent()
    } else {
        theme::fg_3()
    };

    let text = label();
    let galley = p.layout_no_wrap(text.to_string(), font.clone(), ink);
    let icon_gap = 6.0;
    let total_w = icon_size + icon_gap + galley.size().x;
    let max_text_w = (rect.width() - 24.0 - icon_size - icon_gap).max(20.0);
    let start_x = if total_w <= rect.width() - 20.0 {
        rect.center().x - total_w * 0.5
    } else {
        rect.left() + 12.0
    };
    let icon_c = pos2(start_x + icon_size * 0.5, rect.center().y);
    if busy {
        orbiters_ui::feedback::spinner(p, icon_c, icon_size * 0.42, 1.8, icon_ink);
    } else if b > 0.01 {
        widgets::icon_fill(p, icon_c, icons::GAME_CONTROLLER, icon_size, icon_ink);
    } else {
        widgets::icon(p, icon_c, icons::GAME_CONTROLLER, icon_size, icon_ink);
    }
    let text_x = start_x + icon_size + icon_gap;
    if galley.size().x <= max_text_w {
        p.galley(pos2(text_x, rect.center().y - galley.size().y * 0.5), galley, ink);
    } else {
        widgets::text_truncated(
            p,
            pos2(text_x, rect.center().y),
            Align2::LEFT_CENTER,
            &Txt::new(text, font.size).weight(weight::SEMIBOLD).color(ink),
            max_text_w,
        );
    }
}

/// Interactive desktop "Want to play with you" button with optional adjacent Stop chip when active
/// plus right-click context menu (`Stop wanting to play`).
#[allow(clippy::too_many_arguments)]
pub fn desktop_button(
    ui: &mut Ui,
    rect: Rect,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    brightness: f32,
    busy: bool,
    clock: f64,
    reduce_motion: bool,
) -> ButtonAction {
    let b = brightness.clamp(0.0, 1.0);
    let active = b > 0.0;
    let phase = phase_from_clock(clock, reduce_motion);
    let id = Id::unique(("play-intent-btn", id_salt));

    // When active, reserve a compact subtle Stop `×` circle at the right end of `rect` so stopping is also
    // discoverable with a single left-click (in addition to right-click context menu on the pill itself).
    let stop_size = (rect.height() - 6.0).clamp(24.0, 30.0);
    let (pill_rect, stop_rect) = if active && rect.width() >= STOP_CHIP_MIN_W {
        let gap = 6.0;
        let stop = Rect::from_center_size(pos2(rect.right() - stop_size * 0.5, rect.center().y), vec2(stop_size, stop_size));
        let pill = Rect::from_min_max(rect.min, pos2(stop.left() - gap, rect.bottom()));
        (pill, Some(stop))
    } else {
        (rect, None)
    };

    let resp = ui
        .interact(pill_rect, id, Sense::click())
        .on_hover_cursor(if busy { CursorIcon::Default } else { CursorIcon::PointingHand })
        .on_hover_text(if active { tr(CLICK_RESET_TOOLTIP) } else { tr(OFF_TOOLTIP) });

    let mut action = ButtonAction::None;
    if !busy && widgets::activated(&resp) {
        action = ButtonAction::SetOrRefresh;
    }

    // Secondary way to stop: right-click context menu when active.
    if active && !busy {
        resp.context_menu(|ui| {
            if ui.button(tr(STOP_LABEL)).clicked() {
                action = ButtonAction::Stop;
                ui.close();
            }
        });
    }

    let font = theme::font(12.5, weight::SEMIBOLD);
    paint_button(
        ui.painter(),
        pill_rect,
        b,
        phase,
        resp.hovered(),
        resp.is_pointer_button_down_on(),
        busy,
        font,
        14.0,
    );

    if let Some(sr) = stop_rect {
        let stop_resp = ui
            .interact(sr, id.with("stop"), Sense::click())
            .on_hover_cursor(if busy { CursorIcon::Default } else { CursorIcon::PointingHand })
            .on_hover_text(tr(STOP_LABEL));
        let sh = stop_resp.hovered();
        let sp = stop_resp.is_pointer_button_down_on();
        let bg = if sp {
            theme::ink_700()
        } else if sh {
            theme::alpha(theme::DANGER, 0.22)
        } else {
            theme::white(0.08)
        };
        let fg = if sh { theme::DANGER } else { theme::fg_3() };
        ui.painter().circle_filled(sr.center(), sr.width() * 0.5, bg);
        ui.painter().circle_stroke(sr.center(), sr.width() * 0.5, Stroke::new(1.0, theme::white(if sh { 0.22 } else { 0.08 })));
        widgets::icon(ui.painter(), sr.center(), icons::X, 12.0, fg);
        if !busy && widgets::activated(&stop_resp) {
            action = ButtonAction::Stop;
        }
    }

    // Modest ~15 Hz animation ONLY while active, visible on screen, and motion is allowed.
    if active && !reduce_motion && ui.is_rect_visible(rect) {
        ui.ctx().request_repaint_after(DESKTOP_ANIM_STEP);
    }

    action
}

/// The narrowest active button that still holds its Stop chip beside the pill.
const STOP_CHIP_MIN_W: f32 = 196.0;

/// Desired width of the desktop pill button (including room for the optional Stop chip when active).
pub fn desktop_button_width(ui: &Ui, active: bool) -> f32 {
    sized_width(widgets::text_size(ui, &Txt::new(label(), 12.5).weight(weight::SEMIBOLD)).x, active)
}

/// From the label's width: an active button is never too narrow for its Stop chip, whatever the language (a short
/// Japanese label lost the chip, 2026-12-10).
fn sized_width(label_w: f32, active: bool) -> f32 {
    let w = label_w + 48.0;
    if active { (w + 34.0).max(STOP_CHIP_MIN_W) } else { w }
}

/// Paints the blooming/glowing ring around a circular avatar in the "Want to play with you" grid.
pub fn paint_avatar_bloom(p: &Painter, center: Pos2, radius: f32, brightness: f32, phase: f32, hovered: bool) {
    let b = brightness.clamp(0.0, 1.0);
    if b <= 0.001 {
        return;
    }
    let glow = glow_color(phase);
    let breath = 0.86 + 0.14 * (phase * TAU).sin();
    let boost = if hovered { 1.15 } else { 1.0 };
    // Soft outer bloom rings (2 concentric circles, cheap to draw).
    p.circle_filled(center, radius + 7.0 * (0.6 + 0.4 * b), theme::alpha(glow, (0.09 * b * breath * boost).min(0.30)));
    p.circle_filled(center, radius + 3.5 * (0.6 + 0.4 * b), theme::alpha(glow, (0.18 * b * breath * boost).min(0.45)));
    // Crisp glowing border ring.
    p.circle_stroke(
        center,
        radius + 1.2,
        Stroke::new(2.0, theme::alpha(theme::mix(glow, Color32::WHITE, 0.25 * b), (0.30 + 0.70 * b).min(1.0))),
    );
    // Small orbiting glint arc on the ring at high brightness.
    if b > 0.20 {
        let a0 = phase * TAU;
        paint::arc(p, center, radius + 1.3, a0, a0 + 0.85, 2.2, theme::alpha(Color32::WHITE, 0.55 * b));
    }
}

/// Rect of the small top-right hover dismiss `×` button over a circular avatar centered at `center` with `radius`.
pub fn dismiss_cross_rect(center: Pos2, radius: f32) -> Rect {
    let d = (radius * 0.76).clamp(18.0, 22.0);
    let c = pos2(center.x + radius * 0.74, center.y - radius * 0.74);
    Rect::from_center_size(c, vec2(d, d))
}

/// Paints the small top-right `×` dismiss cross over a hovered grid profile picture.
pub fn paint_dismiss_cross(p: &Painter, rect: Rect, hovered: bool, pressed: bool) {
    let bg = if pressed {
        theme::DANGER
    } else if hovered {
        theme::mix(theme::ink_900(), theme::DANGER, 0.55)
    } else {
        theme::alpha(theme::ink_950(), 0.90)
    };
    let fg = if hovered || pressed { Color32::WHITE } else { theme::fg() };
    p.circle_filled(rect.center(), rect.width() * 0.5, bg);
    p.circle_stroke(rect.center(), rect.width() * 0.5, Stroke::new(1.2, theme::white(if hovered { 0.45 } else { 0.22 })));
    widgets::icon(p, rect.center(), icons::X, (rect.width() * 0.52).clamp(9.0, 12.0), fg);
}

/// Tint applied to the avatar texture so fading intents visibly fade toward disappearance over days 7..37.
pub fn avatar_tint(brightness: f32) -> Color32 {
    let b = brightness.clamp(0.0, 1.0);
    // Keep readable even late in the 30-day fade, reaching soft translucency right before day 37.
    let a = ((0.22 + 0.78 * b) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(255, 255, 255, a)
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_active_button_holds_its_stop_chip_even_with_a_short_label() {
        for label_w in [40.0, 80.0, 120.0, 200.0] {
            let w = super::sized_width(label_w, true);
            assert!(w >= super::STOP_CHIP_MIN_W, "{label_w}: {w}");
            assert!(w >= label_w + 48.0 + 34.0);
        }
        assert_eq!(super::sized_width(80.0, false), 128.0, "off: the label alone");
    }

    use super::*;

    #[test]
    fn phase_freezes_under_reduce_motion_and_dismiss_cross_sits_at_top_right() {
        assert_eq!(phase_from_clock(0.0, true), phase_from_clock(1.7, true));
        assert_eq!(phase_from_step(0, true), phase_from_step(11, true));
        let c = pos2(100.0, 100.0);
        let x = dismiss_cross_rect(c, 24.0);
        assert!(x.center().x > c.x && x.center().y < c.y, "top-right of profile pic");
        assert!(avatar_tint(1.0).a() == 255);
        assert!(avatar_tint(0.5).a() < 255 && avatar_tint(0.5).a() > 100);
        assert!(avatar_tint(0.0).a() < avatar_tint(0.5).a());
    }
}
