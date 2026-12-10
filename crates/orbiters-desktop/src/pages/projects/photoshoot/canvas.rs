//! Interactive 4:3 photoshoot preview canvas, text overlay drag/resize with center snap guides,
//! optional VRChat card safe-area guide, interactive OrbitSphere trackball, and Framing card.

use orbiters_i18n::{mark, tr};
use orbiters_projects::photoshoot::{
    StateDto, MAX_PLACEMENT, MAX_REFSHEET_ZOOM, MAX_TEXT_SIZE, MAX_TILT, MAX_ZOOM, MIN_REFSHEET_ZOOM,
    MIN_TEXT_SIZE, MIN_ZOOM,
};
use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, Id, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, Ui, UiBuilder,
    Vec2,
};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, SegOption, Size, Variant};
use orbiters_ui::{feedback, icons, paint};
use std::f32::consts::TAU;

/// Actions triggered by user interaction on the preview canvas or framing controls.
#[derive(Default)]
pub(super) struct CanvasActions {
    /// Preview state changed; `interactive = true` while dragging (renders 320×240 fast JPEG),
    /// `false` on release/click (renders 512×384 lossless PNG).
    pub render: Option<bool>,
    pub begin_turn: bool,
    pub apply_preset: Option<&'static str>,
    pub reset_framing: bool,
    pub browse_image: bool,
    pub clear_custom_image: bool,
}

/// Interactive drag state kept across frames on the canvas.
#[derive(Default)]
pub(super) struct CanvasState {
    pub show_card_guide: bool,
    pub dragging_camera: bool,
    pub turning_camera: bool,
    pub dragging_text: bool,
    pub resizing_text: bool,
    pub text_drag_offset: Vec2,
    pub snap_x: bool,
    pub snap_y: bool,
    pub last_pointer: Option<Pos2>,
}

/// Draws the 4:3 preview stage, toolbar under it, and the Framing card below.
#[allow(clippy::too_many_arguments)]
pub(super) fn show_stage_and_framing(
    ui: &mut Ui,
    state: &mut StateDto,
    canvas: &mut CanvasState,
    preview_tex: Option<&TextureHandle>,
    custom_tex: Option<&TextureHandle>,
    placement_per_frame: [f32; 2],
    ref_sheet_lift_per_view: f32,
    text_bounds: Option<[f32; 4]>,
    text_tab_active: bool,
    rendering: bool,
    max_stage_h: f32,
) -> CanvasActions {
    let mut act = CanvasActions::default();
    let avail_w = ui.available_width().max(240.0);
    let stage_w = avail_w;
    let stage_h = (stage_w * 0.75).round().min(max_stage_h.clamp(150.0, 390.0));
    let stage_w = (stage_h * 4.0 / 3.0).round().min(avail_w);

    // Center the 4:3 stage within the left column.
    let (slot, _) = ui.allocate_exact_size(vec2(avail_w, stage_h), Sense::hover());
    let stage_rect = Rect::from_center_size(slot.center(), vec2(stage_w, stage_h));

    let p = ui.painter().clone();
    widgets::frame(&p, stage_rect, 18.0, theme::ink_950());

    let shown_tex = custom_tex.or(preview_tex);
    if let Some(tex) = shown_tex {
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        paint::squircle_texture(&p, stage_rect.shrink(1.0), [theme::squircle(17.0); 4], tex.id(), uv, Color32::WHITE);
    } else {
        feedback::shimmer(&p, stage_rect.shrink(1.0), 17.0);
        feedback::spinner(&p, stage_rect.center(), 14.0, 2.5, theme::accent());
    }

    // Optional VRChat card safe-area guide overlay (rounded card boundary & center crosshairs).
    if canvas.show_card_guide && custom_tex.is_none() && !state.ref_sheet_open {
        draw_card_guide(&p, stage_rect);
    }

    // Live camera interaction (disabled when previewing a picked local image).
    if custom_tex.is_none() {
        handle_text_overlay(ui, stage_rect, state, canvas, text_bounds, text_tab_active, &mut act);
        handle_stage_camera(ui, stage_rect, state, canvas, placement_per_frame, ref_sheet_lift_per_view, &mut act);
    } else {
        // Subtle pill showing a picked file is loaded instead of the live studio.
        let label = Txt::new(tr("Picked image"), 11.0).weight(weight::MEDIUM).color(Color32::WHITE);
        let tw = widgets::text_size(ui, &label).x + 18.0;
        let badge = Rect::from_min_size(pos2(stage_rect.left() + 12.0, stage_rect.top() + 12.0), vec2(tw, 24.0));
        p.rect_filled(badge, theme::radius(12.0), theme::black(0.65));
        widgets::text(&p, badge.center(), Align2::CENTER_CENTER, &label);
    }

    if rendering && custom_tex.is_none() {
        let pill = Rect::from_center_size(pos2(stage_rect.right() - 22.0, stage_rect.top() + 22.0), vec2(26.0, 26.0));
        ui.painter().circle_filled(pill.center(), 13.0, theme::black(0.55));
        feedback::spinner(ui.painter(), pill.center(), 6.5, 1.8, theme::accent());
    }

    ui.add_space(10.0);

    // Stage action strip: Browse image / Live camera + Card guide toggle + interaction hint.
    let (bar, _) = ui.allocate_exact_size(vec2(avail_w, 32.0), Sense::hover());
    let mut bx = bar.left();
    if custom_tex.is_some() {
        let b = Button::new(tr("Back to live camera")).icon(icons::CAMERA).variant(Variant::Secondary).size(Size::Sm).id_salt("ps-back-live");
        let bw = b.desired_width(ui).min(avail_w * 0.55);
        if widgets::activated(&b.show_at(ui, Rect::from_min_size(pos2(bx, bar.top()), vec2(bw, 32.0)))) {
            act.clear_custom_image = true;
        }
        bx += bw + 8.0;
    } else {
        let b = Button::new(tr("Browse image…")).icon(icons::IMAGE).variant(Variant::Secondary).size(Size::Sm).id_salt("ps-browse");
        let bw = b.desired_width(ui).min(avail_w * 0.45);
        if widgets::activated(&b.show_at(ui, Rect::from_min_size(pos2(bx, bar.top()), vec2(bw, 32.0)))) {
            act.browse_image = true;
        }
        bx += bw + 8.0;

        if !state.ref_sheet_open {
            let guide_btn = Button::new(tr("Card guide"))
                .icon(icons::FRAME_CORNERS)
                .variant(if canvas.show_card_guide { Variant::Primary } else { Variant::Ghost })
                .size(Size::Sm)
                .id_salt("ps-card-guide");
            let gw = guide_btn.desired_width(ui).min(avail_w - (bx - bar.left()));
            if widgets::activated(&guide_btn.show_at(ui, Rect::from_min_size(pos2(bx, bar.top()), vec2(gw, 32.0)))) {
                canvas.show_card_guide = !canvas.show_card_guide;
            }
            bx += gw + 10.0;
        }
    }

    let hint_w = (bar.right() - bx).max(0.0);
    if hint_w > 90.0 && custom_tex.is_none() {
        let hint = if state.ref_sheet_open {
            tr("Drag up/down · Scroll to zoom")
        } else {
            tr("Drag to move · Right-drag to turn · Scroll to zoom")
        };
        // A long translation keeps its first whole parts rather than a word cut short; hovering shows all of it.
        let shown = fitting_parts(hint, |s| widgets::text_size(ui, &Txt::new(s, 11.0)).x <= hint_w);
        let r = widgets::text_truncated(
            ui.painter(),
            pos2(bar.right(), bar.center().y),
            Align2::RIGHT_CENTER,
            &Txt::new(&shown, 11.0).color(theme::fg_3()),
            hint_w,
        );
        if shown != hint {
            ui.interact(r, ui.id().with("ps-stage-hint"), Sense::hover()).on_hover_text(hint);
        }
    }

    ui.add_space(10.0);

    // Framing card under the stage (hidden when previewing a static external image).
    if custom_tex.is_none() {
        draw_framing_card(ui, avail_w, state, &mut act);
    }

    act
}

fn draw_card_guide(p: &egui::Painter, rect: Rect) {
    // VRChat displays avatar thumbnails at 4:3 with rounded corners and slight edge crop on square/tall cards.
    let inner = rect.shrink2(vec2(rect.width() * 0.06, rect.height() * 0.06));
    p.rect_stroke(inner, theme::radius(14.0), Stroke::new(1.2, theme::white(0.45)), StrokeKind::Inside);
    // Square center crop guide (VRChat menu square slots).
    let sq_side = rect.height() * 0.92;
    let sq = Rect::from_center_size(rect.center(), vec2(sq_side, sq_side));
    p.rect_stroke(sq, theme::radius(10.0), Stroke::new(1.0, theme::alpha(theme::accent(), 0.55)), StrokeKind::Inside);
    // Subtle rule-of-thirds ticks at top/bottom.
    let cx = rect.center().x;
    let cy = rect.center().y;
    p.line_segment([pos2(cx, rect.top() + 8.0), pos2(cx, rect.top() + 16.0)], Stroke::new(1.0, theme::white(0.35)));
    p.line_segment([pos2(cx, rect.bottom() - 16.0), pos2(cx, rect.bottom() - 8.0)], Stroke::new(1.0, theme::white(0.35)));
    p.line_segment([pos2(rect.left() + 8.0, cy), pos2(rect.left() + 16.0, cy)], Stroke::new(1.0, theme::white(0.35)));
    p.line_segment([pos2(rect.right() - 16.0, cy), pos2(rect.right() - 8.0, cy)], Stroke::new(1.0, theme::white(0.35)));
}

fn handle_text_overlay(
    ui: &mut Ui,
    stage: Rect,
    state: &mut StateDto,
    canvas: &mut CanvasState,
    text_bounds: Option<[f32; 4]>,
    text_tab_active: bool,
    act: &mut CanvasActions,
) {
    if state.ref_sheet_open || state.text.value.trim().is_empty() {
        canvas.dragging_text = false;
        canvas.resizing_text = false;
        return;
    }
    let Some([bx, by, bw, bh]) = text_bounds else { return };
    if bw <= 0.001 || bh <= 0.001 {
        return;
    }
    let box_rect = Rect::from_min_size(
        pos2(stage.left() + bx * stage.width(), stage.top() + by * stage.height()),
        vec2(bw * stage.width(), bh * stage.height()),
    )
    .expand(6.0)
    .intersect(stage.shrink(4.0));

    let id = Id::unique("ps-text-box");
    let handle_rect = Rect::from_center_size(box_rect.right_bottom(), vec2(16.0, 16.0));
    let clear_rect = Rect::from_center_size(box_rect.right_top(), vec2(20.0, 20.0));

    let resize_resp = ui.interact(handle_rect, id.with("resize"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::ResizeNwSe);
    let clear_resp = ui.interact(clear_rect, id.with("clear"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let box_resp = ui.interact(box_rect, id.with("drag"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::Grab);

    if widgets::activated(&clear_resp) {
        state.text.value.clear();
        act.render = Some(false);
        return;
    }

    if resize_resp.drag_started() {
        canvas.resizing_text = true;
    }
    if resize_resp.dragged() {
        let dy = resize_resp.drag_delta().y / stage.height();
        let next = (state.text.size + dy * 1.4).clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
        if (next - state.text.size).abs() > 1e-4 {
            state.text.size = next;
            act.render = Some(true);
        }
    }
    if resize_resp.drag_stopped() {
        canvas.resizing_text = false;
        act.render = Some(false);
    }

    if box_resp.drag_started() {
        canvas.dragging_text = true;
        if let Some(ptr) = box_resp.interact_pointer_pos() {
            let cur = pos2(stage.left() + state.text.center[0] * stage.width(), stage.top() + state.text.center[1] * stage.height());
            canvas.text_drag_offset = cur - ptr;
        }
    }
    if box_resp.dragged() {
        if let Some(ptr) = box_resp.interact_pointer_pos() {
            let target = ptr + canvas.text_drag_offset;
            let mut nx = ((target.x - stage.left()) / stage.width()).clamp(0.05, 0.95);
            let mut ny = ((target.y - stage.top()) / stage.height()).clamp(0.05, 0.95);
            let snap_dx = 10.0 / stage.width();
            let snap_dy = 10.0 / stage.height();
            canvas.snap_x = (nx - 0.5).abs() < snap_dx;
            canvas.snap_y = (ny - 0.5).abs() < snap_dy;
            if canvas.snap_x {
                nx = 0.5;
            }
            if canvas.snap_y {
                ny = 0.5;
            }
            state.text.center = [nx, ny];
            act.render = Some(true);
        }
    }
    if box_resp.drag_stopped() {
        canvas.dragging_text = false;
        canvas.snap_x = false;
        canvas.snap_y = false;
        act.render = Some(false);
    }

    let active = box_resp.hovered() || resize_resp.hovered() || clear_resp.hovered() || canvas.dragging_text || canvas.resizing_text;
    let target_vis = if active { 1.0 } else if text_tab_active { 0.72 } else { 0.0 };
    let k = anim::value(ui.ctx(), id.with("vis"), target_vis, Spring::SNAPPY).clamp(0.0, 1.0);
    if k > 0.02 {
        let p = ui.painter();
        if canvas.dragging_text && canvas.snap_x {
            let cx = stage.center().x;
            p.line_segment([pos2(cx, stage.top() + 8.0), pos2(cx, stage.bottom() - 8.0)], Stroke::new(1.2, theme::alpha(theme::accent(), 0.75)));
        }
        if canvas.dragging_text && canvas.snap_y {
            let cy = stage.center().y;
            p.line_segment([pos2(stage.left() + 8.0, cy), pos2(stage.right() - 8.0, cy)], Stroke::new(1.2, theme::alpha(theme::accent(), 0.75)));
        }
        p.rect_stroke(box_rect, theme::radius(8.0), Stroke::new(1.5, theme::alpha(theme::accent(), 0.85 * k)), StrokeKind::Outside);
        // Bottom-right resize knob
        p.circle_filled(handle_rect.center(), 5.5, theme::accent().gamma_multiply(k));
        p.circle_stroke(handle_rect.center(), 5.5, Stroke::new(1.2, theme::ink_950().gamma_multiply(k)));
        // Top-right clear × badge
        p.circle_filled(clear_rect.center(), 9.0, theme::ink_900().gamma_multiply(k));
        widgets::icon(p, clear_rect.center(), icons::X, 10.0, Color32::WHITE.gamma_multiply(k));
    }
}

fn handle_stage_camera(
    ui: &mut Ui,
    stage: Rect,
    state: &mut StateDto,
    canvas: &mut CanvasState,
    placement_per_frame: [f32; 2],
    ref_sheet_lift_per_view: f32,
    act: &mut CanvasActions,
) {
    if canvas.dragging_text || canvas.resizing_text {
        return;
    }
    let resp = ui.interact(stage, Id::unique("ps-stage-camera"), Sense::click_and_drag());
    let shift = ui.input(|i| i.modifiers.shift);
    let secondary = ui.input(|i| i.pointer.secondary_down());

    if resp.double_clicked() {
        act.reset_framing = true;
        return;
    }

    if resp.drag_started() {
        canvas.dragging_camera = true;
        canvas.turning_camera = !state.ref_sheet_open && (shift || secondary);
        if canvas.turning_camera {
            act.begin_turn = true;
        }
        canvas.last_pointer = resp.interact_pointer_pos();
    }

    if resp.dragged() {
        let delta = resp.drag_delta();
        if delta.length_sq() > 0.01 {
            if state.ref_sheet_open {
                let scale = if ref_sheet_lift_per_view > 0.001 { ref_sheet_lift_per_view } else { 1.0 };
                let dl = (delta.y / stage.height()) * scale;
                state.ref_sheet_lift = (state.ref_sheet_lift + dl).clamp(-1.5, 1.5);
                act.render = Some(true);
            } else if canvas.turning_camera {
                state.rotation_degrees = wrap_degrees(state.rotation_degrees - delta.x * 0.55);
                state.tilt_degrees = (state.tilt_degrees + delta.y * 0.45).clamp(-MAX_TILT, MAX_TILT);
                act.render = Some(true);
            } else {
                let sx = if placement_per_frame[0].abs() > 1e-4 { placement_per_frame[0] } else { 1.0 };
                let sy = if placement_per_frame[1].abs() > 1e-4 { placement_per_frame[1] } else { 1.0 };
                state.framing_preset = None;
                state.placement[0] = (state.placement[0] - (delta.x / stage.width()) * sx).clamp(-MAX_PLACEMENT, MAX_PLACEMENT);
                state.placement[1] = (state.placement[1] + (delta.y / stage.height()) * sy).clamp(-MAX_PLACEMENT, MAX_PLACEMENT);
                act.render = Some(true);
            }
        }
    }

    if resp.drag_stopped() && canvas.dragging_camera {
        canvas.dragging_camera = false;
        canvas.turning_camera = false;
        act.render = Some(false);
    }

    // Scroll wheel zoom while hovering stage.
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.5 {
            let factor = 1.0025_f32.powf(scroll);
            if state.ref_sheet_open {
                state.ref_sheet_zoom = (state.ref_sheet_zoom * factor).clamp(MIN_REFSHEET_ZOOM, MAX_REFSHEET_ZOOM);
            } else {
                state.framing_preset = None;
                state.zoom = (state.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
            }
            act.render = Some(false);
        }
    }

    let cursor = if canvas.dragging_camera {
        CursorIcon::Grabbing
    } else if shift {
        CursorIcon::AllScroll
    } else {
        CursorIcon::Grab
    };
    let _ = resp.on_hover_cursor(cursor);
}

/// The Framing card's height (thumbnail or ref sheet).
fn framing_card_height(ref_sheet: bool) -> f32 {
    if ref_sheet {
        104.0
    } else {
        158.0
    }
}

/// What the left column holds under the stage: gap, action strip, gap, Framing card.
pub(super) fn under_stage_height(ref_sheet: bool) -> f32 {
    10.0 + 32.0 + 10.0 + framing_card_height(ref_sheet)
}

fn draw_framing_card(ui: &mut Ui, width: f32, state: &mut StateDto, act: &mut CanvasActions) {
    let card_h = framing_card_height(state.ref_sheet_open);
    let (card, _) = ui.allocate_exact_size(vec2(width, card_h), Sense::hover());
    widgets::frame(ui.painter(), card, 16.0, theme::surface());

    let inner = card.shrink2(vec2(14.0, 12.0));
    let mut cu = ui.new_child(UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)).id_salt("ps-framing-card"));

    if state.ref_sheet_open {
        // Header row: Ref sheet framing + Fit button
        let (hdr, _) = cu.allocate_exact_size(vec2(inner.width(), 28.0), Sense::hover());
        widgets::text(cu.painter(), pos2(hdr.left(), hdr.center().y), Align2::LEFT_CENTER, &Txt::new(tr("Ref sheet framing"), 13.0).weight(weight::SEMIBOLD));
        let fit = Button::new(tr("Fit")).icon(icons::ARROW_COUNTER_CLOCKWISE).variant(Variant::Ghost).size(Size::Sm).id_salt("ps-ref-fit");
        let fw = fit.desired_width(&cu);
        if widgets::activated(&fit.show_at(&mut cu, Rect::from_min_size(pos2(hdr.right() - fw, hdr.center().y - 14.0), vec2(fw, 28.0)))) {
            act.reset_framing = true;
        }

        cu.add_space(6.0);
        // Row: Side view toggle + Zoom slider
        let (row, _) = cu.allocate_exact_size(vec2(inner.width(), 34.0), Sense::hover());
        let side_w = 180.0_f32.min(inner.width() * 0.45);
        let mut su = cu.new_child(UiBuilder::new().max_rect(Rect::from_min_size(row.min, vec2(side_w, 34.0))).id_salt("ps-ref-side-u"));
        let side_opts = [SegOption::new(false, tr("Side left")), SegOption::new(true, tr("Side right"))];
        if widgets::segmented(&mut su, "ps-ref-side", &mut state.ref_sheet_side_faces_right, &side_opts, true) {
            act.render = Some(false);
        }

        let z_rect = Rect::from_min_max(pos2(row.left() + side_w + 12.0, row.top() + 3.0), pos2(row.right(), row.bottom() - 3.0));
        let (changed, dragging) = compact_slider(&mut cu, "ps-ref-zoom", z_rect, tr("Zoom"), &mut state.ref_sheet_zoom, MIN_REFSHEET_ZOOM..=MAX_REFSHEET_ZOOM, |v| {
            format!("{v:.2}×")
        });
        if changed {
            act.render = Some(dragging);
        }
        return;
    }

    // Thumbnail mode Framing card:
    // Left side: OrbitSphere (72×72), Right side: Preset pills + Zoom slider + Look at camera row.
    let (hdr, _) = cu.allocate_exact_size(vec2(inner.width(), 28.0), Sense::hover());
    widgets::text(cu.painter(), pos2(hdr.left(), hdr.center().y), Align2::LEFT_CENTER, &Txt::new(tr("Framing"), 13.0).weight(weight::SEMIBOLD));

    // Framing preset pills + Reset button on the right of the header row.
    let reset = IconButton::new(icons::ARROW_COUNTER_CLOCKWISE, mark("Reset framing")).size(28.0, 14.0).id_salt("ps-reset-framing");
    let reset_r = Rect::from_min_size(pos2(hdr.right() - 28.0, hdr.center().y - 14.0), vec2(28.0, 28.0));
    if widgets::activated(&reset.show_at(&mut cu, reset_r)) {
        act.reset_framing = true;
    }

    let presets = [
        (
            "Portrait", // i18n: not shown (protocol preset key)
            tr("Portrait"),
        ),
        (
            "HalfBody", // i18n: not shown (protocol preset key)
            tr("Half body"),
        ),
        (
            "FullBody", // i18n: not shown (protocol preset key)
            tr("Full body"),
        ),
    ];
    let mut px = reset_r.left() - 6.0;
    for (key, label) in presets.iter().rev() {
        let active = state.framing_preset.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(key));
        let txt = Txt::new(*label, 11.5).weight(weight::MEDIUM).color(if active { theme::on_accent() } else { theme::fg_2() });
        let pw = widgets::text_size(&cu, &txt).x + 18.0;
        let pr = Rect::from_min_size(pos2(px - pw, hdr.center().y - 12.0), vec2(pw, 24.0));
        let resp = cu.interact(pr, Id::unique(("ps-preset", *key)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let fill = if active {
            theme::accent()
        } else if resp.hovered() {
            theme::ink_600()
        } else {
            theme::surface_soft()
        };
        cu.painter().rect_filled(pr, theme::radius(12.0), fill);
        widgets::text(cu.painter(), pr.center(), Align2::CENTER_CENTER, &txt);
        if widgets::activated(&resp) {
            act.apply_preset = Some(*key);
        }
        px = pr.left() - 6.0;
    }

    cu.add_space(10.0);

    let (body, _) = cu.allocate_exact_size(vec2(inner.width(), 96.0), Sense::hover());
    // Orbit sphere on the left (78×78)
    let sphere_r = Rect::from_min_size(pos2(body.left(), body.top() + 2.0), vec2(78.0, 78.0));
    draw_orbit_sphere(&mut cu, sphere_r, state, act);
    let angle_lbl = format!("{:.0}° / {:.0}°", state.rotation_degrees, state.tilt_degrees);
    widgets::text(cu.painter(), pos2(sphere_r.center().x, sphere_r.bottom() + 10.0), Align2::CENTER_CENTER, &Txt::new(angle_lbl, 10.5).mono().color(theme::fg_3()));

    // Right column of Framing card: Log Zoom slider + Look at camera toggle + Head/Eyes balance
    let rx = sphere_r.right() + 14.0;
    let rw = (body.right() - rx).max(120.0);

    // Log zoom slider mapped 0..1 <-> ln(MIN_ZOOM)..ln(MAX_ZOOM)
    let zoom_rect = Rect::from_min_size(pos2(rx, body.top()), vec2(rw, 28.0));
    // Both sliders' tracks start at one edge, after the longer label in this language.
    let label_w = slider_label_width(&cu, &[tr("Zoom"), tr("Eyes turn")], rw);
    let mut log_t = zoom_to_t(state.zoom);
    let (z_changed, z_dragging) = compact_slider_with(&mut cu, "ps-zoom", zoom_rect, tr("Zoom"), label_w, &mut log_t, 0.0..=1.0, |t| {
        // As Unity's photoshoot reads it: the camera's zoom itself (1.35× by default).
        format!("{:.2}×", t_to_zoom(t))
    });
    if z_changed {
        state.framing_preset = None;
        state.zoom = t_to_zoom(log_t);
        act.render = Some(z_dragging);
    }

    // Look at the camera toggle row
    let look_rect = Rect::from_min_size(pos2(rx, body.top() + 34.0), vec2(rw, 28.0));
    widgets::icon(cu.painter(), pos2(look_rect.left() + 8.0, look_rect.center().y), icons::EYE, 14.0, theme::fg_3());
    widgets::text(cu.painter(), pos2(look_rect.left() + 24.0, look_rect.center().y), Align2::LEFT_CENTER, &Txt::new(tr("Look at the camera"), 12.5).color(theme::fg()));
    let sw_rect = Rect::from_min_size(pos2(look_rect.right() - 48.0, look_rect.top()), vec2(48.0, 28.0));
    let mut su = cu.new_child(UiBuilder::new().max_rect(sw_rect).id_salt("ps-look-u"));
    if widgets::toggle(&mut su, "ps-look-toggle", &mut state.look_at_camera) {
        act.render = Some(false);
    }

    // Head ↔ Eyes balance slider (active when Look at camera is ON)
    let bal_rect = Rect::from_min_size(pos2(rx, body.top() + 66.0), vec2(rw, 28.0));
    if state.look_at_camera {
        // How much of the turn toward the lens the eyes make (the head makes the rest), as My Avatar's balance.
        let (b_changed, b_dragging) = compact_slider_with(&mut cu, "ps-look-eyes", bal_rect, tr("Eyes turn"), label_w, &mut state.look_with_eyes, 0.0..=1.0, |v| {
            format!("{:.0}%", v * 100.0)
        });
        if b_changed {
            act.render = Some(b_dragging);
        }
    } else {
        widgets::text(
            cu.painter(),
            pos2(bal_rect.left(), bal_rect.center().y),
            Align2::LEFT_CENTER,
            &Txt::new(tr("Turn on to steer the avatar's head and eyes toward the lens."), 11.0).color(theme::fg_4()),
        );
    }
}

/// Interactive trackball sphere matching My Avatar's OrbitSphere: drag to turn yaw & tilt, double-click to face front.
fn draw_orbit_sphere(ui: &mut Ui, rect: Rect, state: &mut StateDto, act: &mut CanvasActions) {
    let id = Id::unique("ps-orbit-sphere");
    let resp = ui.interact(rect, id, Sense::click_and_drag()).on_hover_cursor(CursorIcon::Grab).on_hover_text(tr("Drag to turn the avatar; double-click to face front"));

    if resp.double_clicked() {
        state.rotation_degrees = 0.0;
        state.tilt_degrees = 0.0;
        act.render = Some(false);
    }
    if resp.drag_started() {
        act.begin_turn = true;
    }
    if resp.dragged() {
        let d = resp.drag_delta();
        if d.length_sq() > 0.01 {
            state.rotation_degrees = wrap_degrees(state.rotation_degrees - d.x * 2.1);
            state.tilt_degrees = (state.tilt_degrees + d.y * 1.6).clamp(-MAX_TILT, MAX_TILT);
            act.render = Some(true);
        }
    }
    if resp.drag_stopped() {
        act.render = Some(false);
    }

    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.5 - 2.0;
    let p = ui.painter();
    let hover = anim::toggle(ui.ctx(), id.with("h"), resp.hovered() || resp.dragged(), Spring::SNAPPY);

    // Shaded dark orb
    p.circle_filled(c, r, theme::ink_850());
    p.circle_filled(pos2(c.x - r * 0.22, c.y - r * 0.24), r * 0.55, theme::white(0.04 + 0.03 * hover));
    p.circle_stroke(c, r, Stroke::new(1.2, theme::mix(theme::white(0.12), theme::accent(), hover * 0.6)));

    // Equator & meridian guides
    p.line_segment([pos2(c.x - r + 4.0, c.y), pos2(c.x + r - 4.0, c.y)], Stroke::new(1.0, theme::white(0.08)));
    p.line_segment([pos2(c.x, c.y - r + 4.0), pos2(c.x, c.y + r - 4.0)], Stroke::new(1.0, theme::white(0.08)));

    // Current facing dot projected onto hemisphere
    let yaw = state.rotation_degrees.to_radians();
    let pitch = state.tilt_degrees.to_radians();
    let x = -yaw.sin() * pitch.cos();
    let y = pitch.sin();
    let z = yaw.cos() * pitch.cos();
    let dot = pos2(c.x + x * (r - 6.0), c.y + y * (r - 6.0));
    let front = z >= 0.0;
    let dot_color = if front { theme::accent() } else { theme::alpha(theme::accent(), 0.4) };
    p.line_segment([c, dot], Stroke::new(1.5, theme::alpha(theme::accent(), if front { 0.45 } else { 0.18 })));
    p.circle_filled(dot, if front { 5.5 } else { 4.2 }, dot_color);
    if front {
        p.circle_stroke(dot, 5.5, Stroke::new(1.2, Color32::WHITE));
    }
    let _ = TAU;
}

/// Compact full-width Orbiters-styled slider returning `(changed, still_dragging)`.
pub(super) fn compact_slider(
    ui: &mut Ui,
    id_salt: impl egui::AsIdSalt,
    rect: Rect,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    format: impl Fn(f32) -> String,
) -> (bool, bool) {
    let label_w = slider_label_width(ui, &[label], rect.width());
    compact_slider_with(ui, id_salt, rect, label, label_w, value, range, format)
}

/// Room for a compact slider's label: the widest of `labels` whole, at least 78 px, at most 45% of the row.
pub(super) fn slider_label_width(ui: &Ui, labels: &[&str], row_w: f32) -> f32 {
    let widest = labels.iter().filter(|l| !l.is_empty()).map(|l| widgets::text_size(ui, &Txt::new(*l, 12.0)).x + 10.0).fold(0.0_f32, f32::max);
    if widest == 0.0 {
        0.0
    } else {
        widest.max(78.0).min(row_w * 0.45)
    }
}

/// [`compact_slider`] with the label's room given, so several rows can line their tracks up.
#[allow(clippy::too_many_arguments)]
pub(super) fn compact_slider_with(
    ui: &mut Ui,
    id_salt: impl egui::AsIdSalt,
    rect: Rect,
    label: &str,
    label_w: f32,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    format: impl Fn(f32) -> String,
) -> (bool, bool) {
    let id = ui.scope_id().with(id_salt);
    let (min, max) = (*range.start(), *range.end());
    let label_w = if label.is_empty() { 0.0 } else { label_w };
    let val_w = 50.0;
    let track = Rect::from_min_max(
        pos2(rect.left() + label_w, rect.top()),
        pos2((rect.right() - val_w).max(rect.left() + label_w + 48.0), rect.bottom()),
    );
    let p = ui.painter().clone();
    if !label.is_empty() {
        widgets::text_truncated(&p, pos2(rect.left(), rect.center().y), Align2::LEFT_CENTER, &Txt::new(label, 12.0).color(theme::fg_2()), label_w - 6.0);
    }

    let resp = ui.interact(track, id, Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
    let mut changed = false;
    if let (true, Some(ptr)) = (resp.is_pointer_button_down_on() || resp.dragged(), resp.interact_pointer_pos()) {
        let t = ((ptr.x - track.left()) / track.width()).clamp(0.0, 1.0);
        let next = (min + t * (max - min)).clamp(min, max);
        if (next - *value).abs() > 1e-4 {
            *value = next;
            changed = true;
        }
    }
    let dragging = resp.dragged() || resp.is_pointer_button_down_on();
    if resp.drag_stopped() {
        changed = true;
    }

    let t = if max > min { ((*value - min) / (max - min)).clamp(0.0, 1.0) } else { 0.0 };
    let bar = Rect::from_center_size(track.center(), vec2(track.width(), 5.0));
    p.rect_filled(bar, theme::radius(2.5), theme::white(0.10));
    if t > 0.0 {
        let fill = Rect::from_min_size(bar.min, vec2((bar.width() * t).max(5.0), bar.height()));
        p.rect_filled(fill, theme::radius(2.5), theme::accent());
    }
    let hover = anim::toggle(ui.ctx(), id.with("h"), resp.hovered() || dragging, Spring::SNAPPY);
    p.circle_filled(pos2(bar.left() + bar.width() * t, bar.center().y), 7.5 + 1.0 * hover, Color32::WHITE);
    widgets::text(&p, pos2(rect.right(), rect.center().y), Align2::RIGHT_CENTER, &Txt::new(format(*value), 11.5).mono().color(theme::fg_2()));
    (changed, dragging)
}

pub(super) fn zoom_to_t(zoom: f32) -> f32 {
    let lo = MIN_ZOOM.ln();
    let hi = MAX_ZOOM.ln();
    ((zoom.clamp(MIN_ZOOM, MAX_ZOOM).ln() - lo) / (hi - lo)).clamp(0.0, 1.0)
}

pub(super) fn t_to_zoom(t: f32) -> f32 {
    let lo = MIN_ZOOM.ln();
    let hi = MAX_ZOOM.ln();
    (lo + t.clamp(0.0, 1.0) * (hi - lo)).exp().clamp(MIN_ZOOM, MAX_ZOOM)
}

fn wrap_degrees(mut deg: f32) -> f32 {
    while deg > 180.0 {
        deg -= 360.0;
    }
    while deg < -180.0 {
        deg += 360.0;
    }
    deg
}

/// The longest run of `hint`'s leading " · " parts that `fits`; the first part alone when none does (it is then cut).
fn fitting_parts(hint: &str, fits: impl Fn(&str) -> bool) -> String {
    let parts: Vec<&str> = hint.split(" · ").collect();
    (1..=parts.len()).rev().map(|n| parts[..n].join(" · ")).find(|s| fits(s)).unwrap_or_else(|| parts[0].to_string())
}

#[cfg(test)]
mod hint_tests {
    use super::fitting_parts;

    #[test]
    fn a_long_hint_keeps_whole_parts() {
        let hint = "Glisser : déplacer · Clic droit : pivoter · Molette : zoomer";
        assert_eq!(fitting_parts(hint, |_| true), hint);
        assert_eq!(fitting_parts(hint, |s| s.chars().count() <= 45), "Glisser : déplacer · Clic droit : pivoter");
        assert_eq!(fitting_parts(hint, |s| s.chars().count() <= 20), "Glisser : déplacer");
        assert_eq!(fitting_parts(hint, |_| false), "Glisser : déplacer");
    }
}
