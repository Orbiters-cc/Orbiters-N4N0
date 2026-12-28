//! Camera framing guides: the picker (`Zone::CameraFramingPicker`) and the viewfinder overlay (`Zone::CameraGuide`),
//! in Orbiters' own design (squircle tiles, theme tokens, accent highlight, no framing around floating elements).

use super::look::Tiles as _;
use super::{fit, look, Action, Facts, Item, Look};
use egui::{pos2, vec2, Align2, Color32, Painter, Rect, Shape, Stroke};
use orbiters_core::video::FramingGuide;
use orbiters_i18n::{mark, tr};
use orbiters_ui::theme::{self, weight};
use orbiters_ui::{icons, widgets};

pub const FRAMING: &str = mark("Framing");
pub const NONE: &str = mark("None");
pub const SOCIAL_MEDIA: &str = mark("Social media");
pub const FILM: &str = mark("Broadcast and film");
pub const CROP_VIDEO: &str = mark("Crop video to guide");

/// Height of the framing picker above the camera in VR (`410` wide).
pub const VR_PICKER_TALL: f32 = 266.0;
/// Width and height of the framing picker beside the camera on Desktop (fits from 800x600 up alongside `CameraShareDesk`).
pub const DESK_PICKER_SIZE: [f32; 2] = [198.0, 344.0];

fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

/// Interactive items inside `Zone::CameraFramingPicker` for a panel of `w x h` units.
pub fn picker_items(w: f32, h: f32, facts: &Facts) -> Vec<Item> {
    let pad = 12.0;
    let wide = w >= 320.0;
    let mut out = vec![Item { action: Action::Idle, rect: r(0.0, 0.0, w, h), look: Look::FramingCard }];

    // Header: None pill + close button at top right.
    let close_sz = 26.0;
    let close_x = w - pad - close_sz;
    out.push(Item {
        action: Action::CameraFraming,
        rect: r(close_x, pad, close_sz, close_sz),
        look: Look::Close,
    });
    let none_w = if wide { 76.0 } else { 62.0 };
    out.push(Item {
        action: Action::FramingSet(FramingGuide::None),
        rect: r(close_x - 6.0 - none_w, pad, none_w, close_sz),
        look: Look::FramingNone,
    });

    let inner_w = w - 2.0 * pad;
    let gap = 6.0;
    if wide {
        // VR layout: 5 columns x 1 row for Social media, 5 columns x 1 row for Broadcast and film.
        let card_w = (inner_w - 4.0 * gap) / 5.0;
        let card_h = 54.0;
        let social_y = pad + 32.0 + 18.0;
        for (i, guide) in FramingGuide::SOCIAL.into_iter().enumerate() {
            out.push(Item {
                action: Action::FramingSet(guide),
                rect: r(pad + i as f32 * (card_w + gap), social_y, card_w, card_h),
                look: Look::FramingChoice(guide),
            });
        }
        let film_y = social_y + card_h + 28.0;
        for (i, guide) in FramingGuide::FILM.into_iter().enumerate() {
            out.push(Item {
                action: Action::FramingSet(guide),
                rect: r(pad + i as f32 * (card_w + gap), film_y, card_w, card_h),
                look: Look::FramingChoice(guide),
            });
        }
        if facts.camera.can_record() {
            let toggle_y = film_y + card_h + 14.0;
            out.push(Item {
                action: Action::FramingCropToggle,
                rect: r(pad, toggle_y, inner_w, 34.0),
                look: Look::FramingCropToggle,
            });
        }
    } else {
        // Desktop layout: 3 columns x 2 rows per section so it stays compact beside VRChat's camera panel.
        let card_w = (inner_w - 2.0 * gap) / 3.0;
        let card_h = 46.0;
        let social_y = pad + 32.0 + 18.0;
        for (i, guide) in FramingGuide::SOCIAL.into_iter().enumerate() {
            let (col, row) = (i % 3, i / 3);
            out.push(Item {
                action: Action::FramingSet(guide),
                rect: r(pad + col as f32 * (card_w + gap), social_y + row as f32 * (card_h + gap), card_w, card_h),
                look: Look::FramingChoice(guide),
            });
        }
        let film_y = social_y + 2.0 * card_h + gap + 24.0;
        for (i, guide) in FramingGuide::FILM.into_iter().enumerate() {
            let (col, row) = (i % 3, i / 3);
            out.push(Item {
                action: Action::FramingSet(guide),
                rect: r(pad + col as f32 * (card_w + gap), film_y + row as f32 * (card_h + gap), card_w, card_h),
                look: Look::FramingChoice(guide),
            });
        }
        if facts.camera.can_record() {
            let toggle_y = film_y + 2.0 * card_h + gap + 12.0;
            out.push(Item {
                action: Action::FramingCropToggle,
                rect: r(pad, toggle_y, inner_w, 34.0),
                look: Look::FramingCropToggle,
            });
        }
    }
    out
}

/// Paints the background card and section headings of the framing picker.
pub fn draw_card(p: &Painter, rect: Rect) {
    let pad = 12.0;
    let wide = rect.width() >= 320.0;
    let round = look::radius(look::CARD_RADIUS);
    p.tile_filled(rect, round, look::opaque());
    p.tile_stroke(rect.shrink(0.5), round, Stroke::new(1.0, Color32::from_white_alpha(26)), egui::StrokeKind::Middle);

    // Header title
    let title_font = look::font(14.0, weight::BOLD);
    let title = fit(p, tr(FRAMING), &title_font, rect.width() - 120.0);
    p.text(pos2(rect.left() + pad, rect.top() + pad + 13.0), Align2::LEFT_CENTER, title, title_font, look::label());

    let head_font = look::font(11.0, weight::SEMIBOLD);
    let social_head_y = rect.top() + pad + 32.0 + 7.0;
    p.text(
        pos2(rect.left() + pad, social_head_y),
        Align2::LEFT_CENTER,
        fit(p, tr(SOCIAL_MEDIA), &head_font, rect.width() - 2.0 * pad),
        head_font.clone(),
        look::muted(),
    );

    let gap = 6.0;
    let film_head_y = if wide {
        let card_h = 54.0;
        let social_y = rect.top() + pad + 32.0 + 18.0;
        // Subtle divider between sections
        let div_y = social_y + card_h + 9.0;
        p.line_segment(
            [pos2(rect.left() + pad, div_y), pos2(rect.right() - pad, div_y)],
            Stroke::new(1.0, Color32::from_white_alpha(18)),
        );
        social_y + card_h + 19.0
    } else {
        let card_h = 46.0;
        let social_y = rect.top() + pad + 32.0 + 18.0;
        let div_y = social_y + 2.0 * card_h + gap + 6.0;
        p.line_segment(
            [pos2(rect.left() + pad, div_y), pos2(rect.right() - pad, div_y)],
            Stroke::new(1.0, Color32::from_white_alpha(18)),
        );
        social_y + 2.0 * card_h + gap + 15.0
    };
    p.text(
        pos2(rect.left() + pad, film_head_y),
        Align2::LEFT_CENTER,
        fit(p, tr(FILM), &head_font, rect.width() - 2.0 * pad),
        head_font,
        look::muted(),
    );
}

/// Paints the "None" pill button in the picker header.
pub fn draw_none(p: &Painter, rect: Rect, active: bool, hovered: bool, pressed: bool) {
    let round = look::radius(rect.height() / 2.0);
    let accent = look::accent();
    let fill = if active {
        if pressed { theme::mix(accent, Color32::BLACK, 0.2) } else if hovered { theme::mix(accent, Color32::WHITE, 0.14) } else { accent }
    } else if pressed {
        look::tile_down()
    } else if hovered {
        look::tile_hover()
    } else {
        look::tile()
    };
    p.tile_filled(rect, round, fill);
    if hovered && !active {
        p.tile_stroke(rect.shrink(0.5), round, Stroke::new(1.2, accent), egui::StrokeKind::Inside);
    }
    let font = look::font(11.5, weight::SEMIBOLD);
    let ink = if active { look::on_accent() } else { look::label() };
    p.text(rect.center(), Align2::CENTER_CENTER, fit(p, tr(NONE), &font, rect.width() - 10.0), font, ink);
}

/// Paints one framing preset card: a clean miniature 16:9 frame showing the inner crop outline + ratio label underneath.
pub fn draw_choice(p: &Painter, rect: Rect, guide: FramingGuide, active: bool, hovered: bool, pressed: bool) {
    let round = look::radius(look::TILE_RADIUS);
    let accent = look::accent();
    let fill = if active {
        theme::mix(look::tile(), accent, if pressed { 0.32 } else if hovered { 0.42 } else { 0.28 })
    } else if pressed {
        look::tile_down()
    } else if hovered {
        look::tile_hover()
    } else {
        look::tile()
    };
    p.tile_filled(rect, round, fill);
    if active {
        p.tile_stroke(rect.shrink(0.75), round, Stroke::new(1.5, accent), egui::StrokeKind::Inside);
    } else if hovered {
        p.tile_stroke(rect.shrink(0.75), round, Stroke::new(1.2, theme::alpha(accent, 0.7)), egui::StrokeKind::Inside);
    }

    // Miniature 16:9 frame glyph in upper portion of the card.
    let frame_w = (rect.width() - 22.0).clamp(24.0, 36.0);
    let frame_h = (frame_w * 9.0 / 16.0).round();
    let frame_rect = Rect::from_center_size(pos2(rect.center().x, rect.top() + 8.0 + frame_h / 2.0), vec2(frame_w, frame_h));
    p.rect_filled(frame_rect, 2.0, Color32::from_black_alpha(70));
    p.rect_stroke(frame_rect, 2.0, Stroke::new(1.0, Color32::from_white_alpha(if active { 110 } else { 65 })), egui::StrokeKind::Inside);

    let [x0, y0, x1, y1] = guide.normalized_crop(16.0 / 9.0);
    let inner = Rect::from_min_max(
        pos2(frame_rect.left() + x0 * frame_rect.width(), frame_rect.top() + y0 * frame_rect.height()),
        pos2(frame_rect.left() + x1 * frame_rect.width(), frame_rect.top() + y1 * frame_rect.height()),
    );
    let inner_fill = if active { theme::alpha(accent, 0.22) } else { Color32::from_white_alpha(20) };
    let inner_stroke = if active { accent } else if hovered { Color32::WHITE } else { Color32::from_white_alpha(180) };
    p.rect_filled(inner, 1.0, inner_fill);
    p.rect_stroke(inner, 1.0, Stroke::new(1.4, inner_stroke), egui::StrokeKind::Inside);

    let label = guide.ratio_label().unwrap_or("");
    let font = look::font(11.0, if active { weight::BOLD } else { weight::MEDIUM });
    p.text(
        pos2(rect.center().x, rect.bottom() - 10.0),
        Align2::CENTER_CENTER,
        label,
        font,
        if active { Color32::WHITE } else { look::label() },
    );
}

/// Paints the "Crop video to guide" switch row at the bottom of the picker.
pub fn draw_crop_toggle(p: &Painter, rect: Rect, on: bool, guide_active: bool, hovered: bool, pressed: bool) {
    let round = look::radius(look::TILE_RADIUS);
    let accent = look::accent();
    let fill = if pressed {
        look::tile_down()
    } else if hovered {
        look::tile_hover()
    } else {
        look::tile()
    };
    p.tile_filled(rect, round, fill);
    if hovered {
        p.tile_stroke(rect.shrink(0.5), round, Stroke::new(1.2, theme::alpha(accent, 0.7)), egui::StrokeKind::Inside);
    }
    let compact = rect.width() < 230.0;
    let switch_w = if compact { 28.0 } else { 32.0 };
    let switch_h = if compact { 16.0 } else { 18.0 };
    let switch = Rect::from_center_size(pos2(rect.right() - 9.0 - switch_w / 2.0, rect.center().y), vec2(switch_w, switch_h));
    let track_col = if on {
        if guide_active { accent } else { theme::alpha(accent, 0.55) }
    } else {
        Color32::from_white_alpha(38)
    };
    p.rect_filled(switch, switch_h / 2.0, track_col);
    let knob_x = if on { switch.right() - switch_h / 2.0 } else { switch.left() + switch_h / 2.0 };
    p.circle_filled(pos2(knob_x, switch.center().y), (switch_h / 2.0) - 2.5, if on { orbiters_ui::look::knob_on(accent, look::on_accent()) } else { Color32::WHITE });

    let icon_x = rect.left() + if compact { 12.0 } else { 14.0 };
    let text_x = rect.left() + if compact { 22.0 } else { 26.0 };
    widgets::icon(p, pos2(icon_x, rect.center().y), icons::CROP, if compact { 13.0 } else { 14.0 }, if on { accent } else { look::muted() });
    let font = look::font(if compact { 10.5 } else { 11.5 }, weight::MEDIUM);
    let room = (switch.left() - text_x - 6.0).max(20.0);
    p.text(
        pos2(text_x, rect.center().y),
        Align2::LEFT_CENTER,
        fit(p, tr(CROP_VIDEO), &font, room),
        font,
        look::label(),
    );
}

/// Paints the framing guide directly over VRChat's camera viewfinder (`Zone::CameraGuide`):
/// dims the area outside the centred crop computed from `source_aspect` and draws a thin, crisp crop line.
pub fn draw_guide(p: &Painter, rect: Rect, guide: FramingGuide, source_aspect: f32) {
    if !guide.is_active() || !rect.is_positive() {
        return;
    }
    let rect = picture_rect(rect, source_aspect);
    let [x0, y0, x1, y1] = guide.normalized_crop(source_aspect);
    let crop = Rect::from_min_max(
        pos2(rect.left() + x0 * rect.width(), rect.top() + y0 * rect.height()),
        pos2(rect.left() + x1 * rect.width(), rect.top() + y1 * rect.height()),
    );
    let dim = Color32::from_black_alpha(132);

    // Four non-overlapping matte bands outside the crop so semi-transparent alpha never doubles at corners.
    if crop.top() > rect.top() + 0.5 {
        p.rect_filled(Rect::from_min_max(rect.left_top(), pos2(rect.right(), crop.top())), 0.0, dim);
    }
    if crop.bottom() < rect.bottom() - 0.5 {
        p.rect_filled(Rect::from_min_max(pos2(rect.left(), crop.bottom()), rect.right_bottom()), 0.0, dim);
    }
    if crop.left() > rect.left() + 0.5 {
        p.rect_filled(Rect::from_min_max(pos2(rect.left(), crop.top()), pos2(crop.left(), crop.bottom())), 0.0, dim);
    }
    if crop.right() < rect.right() - 0.5 {
        p.rect_filled(Rect::from_min_max(pos2(crop.right(), crop.top()), pos2(rect.right(), crop.bottom())), 0.0, dim);
    }

    // Crisp crop line: subtle dark halo so white stays visible over snow/sky, then clean 1.25 pt white line.
    let inset = crop.shrink(0.75);
    p.rect_stroke(inset, 0.0, Stroke::new(2.5, Color32::from_black_alpha(115)), egui::StrokeKind::Middle);
    p.rect_stroke(inset, 0.0, Stroke::new(1.25, Color32::from_white_alpha(230)), egui::StrokeKind::Middle);

    // Subtle corner marks so full-frame guides (16:9, 1.77) still read unmistakably.
    let arm = (inset.width().min(inset.height()) * 0.1).clamp(8.0, 18.0);
    for (corner, (dx, dy)) in [
        (inset.left_top(), (1.0, 1.0)),
        (inset.right_top(), (-1.0, 1.0)),
        (inset.left_bottom(), (1.0, -1.0)),
        (inset.right_bottom(), (-1.0, -1.0)),
    ] {
        let pts = vec![corner + vec2(0.0, dy * arm), corner, corner + vec2(dx * arm, 0.0)];
        p.add(Shape::line(pts, Stroke::new(2.2, Color32::from_white_alpha(245))));
    }
}

/// Fit the camera picture inside its measured viewfinder when the stream and the
/// viewfinder have different aspects. The toolbar lies outside the viewfinder.
fn picture_rect(viewfinder: Rect, aspect: f32) -> Rect {
    if !aspect.is_finite() || aspect <= 0.0 { return viewfinder; }
    let h = viewfinder.height().min(viewfinder.width() / aspect);
    Rect::from_center_size(viewfinder.center(), vec2(h * aspect, h))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn square_stream_inside_a_wide_viewfinder_has_a_square_guide() {
        let panel = r(12., 34., 640., 360.);
        assert_eq!(picture_rect(panel, 1.), r(152., 34., 360., 360.));
        assert_eq!(picture_rect(panel, 16./9.), panel);
    }
}
