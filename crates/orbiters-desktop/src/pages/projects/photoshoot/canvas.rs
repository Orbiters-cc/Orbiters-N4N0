//! Interactive 4:3 photoshoot preview canvas, text overlay drag/resize with center snap guides,
//! VRChat's own avatar card around the picture (`vrc_card`) or the picture alone, and My Avatar's Framing card (`OrbitSphere`, `ScrubDial`, presets).

use super::vrc_card;
use super::orbit_sphere::{
    draw_compact_toggle, draw_orbit_sphere, draw_scrub_dial, draw_segmented_bar, wrap_degrees, BarOption,
    ScrubDialSpec,
};
use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, Id, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, Ui, UiBuilder,
    Vec2,
};
use orbiters_i18n::{tr, tr_ctx};
use orbiters_projects::photoshoot::{
    StateDto, DEFAULT_ZOOM, FOCUS_POINT, MAX_PLACEMENT, MAX_REFSHEET_ZOOM, MAX_TEXT_SIZE, MAX_TILT, MAX_ZOOM, MIN_REFSHEET_ZOOM,
    MIN_TEXT_SIZE, MIN_ZOOM,
};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};
use orbiters_ui::{feedback, icons, paint};

/// Actions triggered by user interaction on the preview canvas or framing controls.
#[derive(Default)]
pub(super) struct CanvasActions {
    /// Preview state changed; `true` while it goes on changing (a drag, the wheel), `false` once done (a release, a click).
    pub render: Option<bool>,
    /// The stage's size on screen, in points.
    pub stage: Option<Vec2>,
    pub begin_turn: bool,
    pub apply_preset: Option<&'static str>,
    pub reset_framing: bool,
    pub browse_image: bool,
    pub clear_custom_image: bool,
    /// Save PNG of the ref sheet (a save dialog, then the full-size sheet written there).
    pub save_png: bool,
}

/// Interactive drag state kept across frames on the canvas.
#[derive(Default)]
pub(super) struct CanvasState {
    /// The picture alone, whole, instead of on VRChat's card.
    pub plain: bool,
    pub dragging_camera: bool,
    pub turning_camera: bool,
    pub dragging_text: bool,
    pub resizing_text: bool,
    pub text_drag_offset: Vec2,
    pub snap_x: bool,
    pub snap_y: bool,
    pub last_pointer: Option<Pos2>,
    /// The Effects tab is open: depth of field's focus dot shows on the picture when it has one.
    pub effects_tab: bool,
    pub dragging_focus: bool,
    /// The distance in focus in the picture shown, when the Toolkit says it.
    pub focus: Option<f32>,
}

/// The Framing card's height (thumbnail or ref sheet), adapting cleanly between minimum (1040×700) and large windows.
fn framing_card_height(ref_sheet: bool, compact: bool) -> f32 {
    if ref_sheet {
        136.0
    } else if compact {
        208.0
    } else {
        224.0
    }
}

/// What the left column holds under the stage: gap, action strip, gap, Framing card.
pub(super) fn under_stage_height(ref_sheet: bool, body_h: f32) -> f32 {
    let compact = body_h < 560.0;
    8.0 + 30.0 + 8.0 + framing_card_height(ref_sheet, compact)
}

/// Draws the 4:3 (or 16:9 ref sheet) preview stage, action strip under it, and the Framing card below.
#[allow(clippy::too_many_arguments)]
pub(super) fn show_stage_and_framing(
    ui: &mut Ui,
    state: &mut StateDto,
    canvas: &mut CanvasState,
    preview_tex: Option<&TextureHandle>,
    custom_tex: Option<&TextureHandle>,
    about: &vrc_card::About,
    placement_per_frame: [f32; 2],
    ref_sheet_lift_per_view: f32,
    text_bounds: Option<[f32; 4]>,
    text_tab_active: bool,
    rendering: bool,
    body_h: f32,
) -> CanvasActions {
    let mut act = CanvasActions::default();
    let compact = body_h < 560.0;
    let max_stage_h = (body_h - under_stage_height(state.ref_sheet_open, body_h)).clamp(150.0, 390.0);
    let avail_w = ui.available_width().max(240.0);
    let aspect = if state.ref_sheet_open { 16.0 / 9.0 } else { 4.0 / 3.0 };
    let stage_h = (avail_w / aspect).round().min(max_stage_h);
    let stage_w = (stage_h * aspect).round().min(avail_w);

    // Center the stage within the left column.
    let (slot, _) = ui.allocate_exact_size(vec2(avail_w, stage_h), Sense::hover());
    let p = ui.painter().clone();
    let on_card = !canvas.plain && !state.ref_sheet_open;
    let shown_tex = custom_tex.or(preview_tex);

    // VRChat's card in its menu, across the column; or the picture alone. Both take the same height, so nothing moves between them.
    // `picture` is the whole 4:3 picture on screen, `seen` the part of it that shows.
    let (stage_rect, picture, seen) = if on_card {
        let shown = match (custom_tex, preview_tex) {
            (Some(t), _) => vrc_card::Shown::Picked(t),
            (None, Some(t)) => vrc_card::Shown::Live(t),
            (None, None) => vrc_card::Shown::Waiting,
        };
        let at = vrc_card::show(ui, slot, about, shown);
        (slot, at.picture, at.media)
    } else {
        let r = Rect::from_center_size(slot.center(), vec2(stage_w, stage_h));
        (r, r, r)
    };
    act.stage = Some(picture.size());

    if !on_card {
        widgets::frame(&p, stage_rect, 16.0, theme::ink_950());
        p.rect_stroke(stage_rect, theme::radius(16.0), Stroke::new(1.0, theme::white(0.06)), StrokeKind::Inside);

        if let Some(tex) = shown_tex {
            // At the picture's own aspect: a picture of another shape (one asked before the mode changed) is fitted, never stretched.
            let (uv, at) = true_aspect(stage_rect.shrink(1.0), tex.size_vec2());
            orbiters_ui::retro::keep(&p, at);
            paint::squircle_texture(&p, at, [theme::squircle(15.0); 4], tex.id(), uv, Color32::WHITE);
        } else {
            feedback::shimmer(&p, stage_rect.shrink(1.0), 15.0);
            feedback::spinner(&p, stage_rect.center(), 14.0, 2.5, theme::accent());
        }
    }

    // Live camera interaction (disabled when previewing a picked local image).
    let mut stage_hovered = false;
    if custom_tex.is_none() {
        handle_text_overlay(ui, picture, seen, state, canvas, text_bounds, text_tab_active, &mut act);
        stage_hovered = handle_stage_camera(ui, picture, seen, state, canvas, placement_per_frame, ref_sheet_lift_per_view, &mut act);
        handle_focus_dot(ui, picture, seen, state, canvas, &mut act);
    } else if !on_card {
        let label = Txt::new(tr("Picked image"), 11.0).weight(weight::MEDIUM).color(Color32::WHITE);
        let tw = widgets::text_size(ui, &label).x + 18.0;
        let badge = Rect::from_min_size(pos2(stage_rect.left() + 12.0, stage_rect.top() + 12.0), vec2(tw, 24.0));
        p.rect_filled(badge, theme::radius(12.0), theme::black(0.65));
        widgets::text(&p, badge.center(), Align2::CENTER_CENTER, &label);
    }

    // Floating hover hint pill at bottom center of preview (matches My Avatar's `.ps-surface__hint`).
    let show_hint = custom_tex.is_none() && stage_hovered && !canvas.dragging_camera && !canvas.dragging_text && !canvas.resizing_text;
    let hint_k = anim::toggle(ui.ctx(), Id::unique("ps-stage-hint-k"), show_hint, Spring::SNAPPY);
    if hint_k > 0.02 {
        let hint = if state.ref_sheet_open {
            tr("Drag up/down · Scroll to zoom")
        } else {
            tr("Drag to move · Scroll to zoom · Shift-drag to turn and tilt")
        };
        let max_pill_w = (stage_rect.width() - 24.0).max(80.0);
        let shown = fitting_parts(hint, |s| widgets::text_size(ui, &Txt::new(s, 10.5)).x + 18.0 <= max_pill_w);
        let tw = widgets::text_size(ui, &Txt::new(&shown, 10.5)).x.min(max_pill_w - 18.0);
        let pill_w = tw + 18.0;
        let y_off = 4.0 * (1.0 - hint_k);
        // Under the card, on the menu; over the picture when it is alone.
        let up = if on_card { (stage_rect.height() / 30.0).max(13.0) } else { 18.0 };
        let pill = Rect::from_center_size(pos2(stage_rect.center().x, stage_rect.bottom() - up + y_off), vec2(pill_w, 22.0));
        p.rect_filled(pill, theme::radius(10.0), theme::black(0.74 * hint_k));
        widgets::text_truncated(
            &p,
            pill.center(),
            Align2::CENTER_CENTER,
            &Txt::new(&shown, 10.5).color(theme::white(0.92 * hint_k)),
            pill_w - 14.0,
        );
    }

    if rendering && custom_tex.is_none() {
        let pill = Rect::from_center_size(pos2(stage_rect.right() - 22.0, stage_rect.top() + 22.0), vec2(26.0, 26.0));
        ui.painter().circle_filled(pill.center(), 13.0, theme::black(0.55));
        feedback::spinner(ui.painter(), pill.center(), 6.5, 1.8, theme::accent());
    }

    ui.add_space(8.0);

    // Compact action bar under stage: Browse image / Live camera, the card or the picture alone, Live shot readout (My Avatar's Shots row).
    let (bar, _) = ui.allocate_exact_size(vec2(avail_w, 30.0), Sense::hover());
    let mut bx = bar.left();
    if custom_tex.is_some() {
        let b = Button::new(tr("Back to live camera")).icon(icons::CAMERA).variant(Variant::Secondary).size(Size::Sm).id_salt("ps-back-live");
        let bw = b.desired_width(ui).min(avail_w * 0.60);
        if widgets::activated(&b.show_at(ui, Rect::from_min_size(pos2(bx, bar.top()), vec2(bw, 30.0)))) {
            act.clear_custom_image = true;
        }
        bx += bw + 8.0;
    } else if !state.ref_sheet_open {
        let b = Button::new(tr("Browse image…")).icon(icons::IMAGE).variant(Variant::Secondary).size(Size::Sm).id_salt("ps-browse");
        let bw = b.desired_width(ui).min(avail_w * 0.45);
        if widgets::activated(&b.show_at(ui, Rect::from_min_size(pos2(bx, bar.top()), vec2(bw, 30.0)))) {
            act.browse_image = true;
        }
        bx += bw + 8.0;
    } else {
        // Batch 1213: the ref sheet, full size, to a file of the person's choice.
        let b = Button::new(tr("Save PNG")).icon(icons::DOWNLOAD_SIMPLE).variant(Variant::Secondary).size(Size::Sm).id_salt("ps-save-png");
        let bw = b.desired_width(ui).min(avail_w * 0.45);
        let resp = b.show_at(ui, Rect::from_min_size(pos2(bx, bar.top()), vec2(bw, 30.0)));
        if widgets::activated(&resp.on_hover_text(tr("Saves the reference sheet at full size (1920 × 1080) where you choose"))) {
            act.save_png = true;
        }
        bx += bw + 8.0;
    }

    if !state.ref_sheet_open {
        // Batch 1234: as VRChat shows it, or the whole picture.
        let options = [
            BarOption { value: false, label: tr("VRChat card"), hint: Some(tr("As VRChat shows it in its menu")), dot: false },
            BarOption { value: true, label: tr("Picture"), hint: Some(tr("The whole picture, as it is saved")), dot: false },
        ];
        let wide: f32 = options.iter().map(|o| widgets::text_size(ui, &Txt::new(o.label, 12.0).weight(weight::MEDIUM)).x + 22.0).sum::<f32>() + 6.0;
        let w = wide.min((bar.right() - bx).max(80.0));
        let mut plain = Some(canvas.plain);
        if draw_segmented_bar(ui, "ps-card-or-picture", Rect::from_min_size(pos2(bx, bar.top()), vec2(w, 30.0)), &mut plain, &options) {
            canvas.plain = plain.unwrap_or_default();
        }
        bx += w + 10.0;
    }

    // Right side of bar: calm status dot + resolution readout matching My Avatar's `Live · 1200×900` / `Live · 1920×1080`.
    let right_room = (bar.right() - bx).max(0.0);
    if right_room > 72.0 && custom_tex.is_none() {
        let live_lbl = if state.ref_sheet_open {
            tr("Live · 1920×1080")
        } else {
            tr("Live · 1200×900")
        };
        let txt = Txt::new(live_lbl, 11.0).color(theme::fg_3());
        let tw = widgets::text_size(ui, &txt).x;
        if tw + 14.0 <= right_room {
            let text_r = widgets::text(ui.painter(), pos2(bar.right(), bar.center().y), Align2::RIGHT_CENTER, &txt);
            ui.painter().circle_filled(pos2(text_r.left() - 9.0, bar.center().y), 3.5, theme::accent());
        }
    }

    ui.add_space(8.0);

    // Framing card under the stage (hidden when previewing a static external image).
    if custom_tex.is_none() {
        draw_framing_card(ui, avail_w, compact, state, &mut act);
    }

    act
}

/// Where a picture of `size` pixels is drawn in `stage`, and which part of it: the whole of it, centred at its own aspect, when it
/// is a little narrower or wider than the stage (what was cropped would be the avatar); the stage filled when the shapes match.
pub(super) fn true_aspect(stage: Rect, size: Vec2) -> (Rect, Rect) {
    let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    if size.x <= 0.0 || size.y <= 0.0 || stage.height() <= 0.0 {
        return (full, stage);
    }
    let (pic, room) = (size.x / size.y, stage.width() / stage.height());
    if (pic / room - 1.0).abs() < 0.01 {
        return (full, stage);
    }
    let fitted = if pic > room { vec2(stage.width(), stage.width() / pic) } else { vec2(stage.height() * pic, stage.height()) };
    (full, Rect::from_center_size(stage.center(), fitted))
}

/// The text's box on the picture (`stage`: the whole of it on screen; `seen`: the part that shows, all that is drawn on or pressed).
#[allow(clippy::too_many_arguments)]
fn handle_text_overlay(
    ui: &mut Ui,
    stage: Rect,
    seen: Rect,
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
    .intersect(seen.shrink(4.0));
    // The card cuts the picture above and below: a text wholly out of it is moved on the picture alone.
    if box_rect.width() < 8.0 || box_rect.height() < 8.0 {
        canvas.dragging_text = false;
        canvas.resizing_text = false;
        return;
    }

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
            p.line_segment([pos2(cx, seen.top() + 8.0), pos2(cx, seen.bottom() - 8.0)], Stroke::new(1.2, theme::alpha(theme::accent(), 0.75)));
        }
        if canvas.dragging_text && canvas.snap_y {
            let cy = stage.center().y;
            p.line_segment([pos2(stage.left() + 8.0, cy), pos2(stage.right() - 8.0, cy)], Stroke::new(1.2, theme::alpha(theme::accent(), 0.75)));
        }
        p.rect_stroke(box_rect, theme::radius(8.0), Stroke::new(1.5, theme::alpha(theme::accent(), 0.85 * k)), StrokeKind::Outside);
        p.circle_filled(handle_rect.center(), 5.5, theme::accent().gamma_multiply(k));
        p.circle_stroke(handle_rect.center(), 5.5, Stroke::new(1.2, theme::ink_950().gamma_multiply(k)));
        p.circle_filled(clear_rect.center(), 9.0, theme::ink_900().gamma_multiply(k));
        widgets::icon(p, clear_rect.center(), icons::X, 10.0, Color32::WHITE.gamma_multiply(k));
    }
}

/// Depth of field's focus dot, dragged over what is to be sharp (as the photo editor's in Edit in 3D).
fn handle_focus_dot(ui: &mut Ui, stage: Rect, seen: Rect, state: &mut StateDto, canvas: &mut CanvasState, act: &mut CanvasActions) {
    let fx = &mut state.effects;
    let lens = fx.lens.as_mut().filter(|l| fx.depth_of_field.on && l.focus == FOCUS_POINT);
    let Some(lens) = lens.filter(|_| canvas.effects_tab && !state.ref_sheet_open) else {
        canvas.dragging_focus = false;
        return;
    };
    let at = stage.min + vec2(lens.point[0], lens.point[1]) * stage.size();
    let resp = ui
        .interact(Rect::from_center_size(at, vec2(44.0, 44.0)).intersect(seen.expand(1.0)), Id::unique("ps-focus-dot"), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::Grab);
    if resp.drag_started() {
        canvas.dragging_focus = true;
    }
    if resp.dragged() && resp.drag_delta() != Vec2::ZERO {
        // Never dragged where the card cuts the picture: it could not be seen there.
        let to = seen.clamp(at + resp.drag_delta()) - stage.min;
        lens.point = [(to.x / stage.width()).clamp(0.0, 1.0), (to.y / stage.height()).clamp(0.0, 1.0)];
        act.render = Some(true);
    }
    if resp.drag_stopped() {
        canvas.dragging_focus = false;
        act.render = Some(false);
    }
    let at = stage.min + vec2(lens.point[0], lens.point[1]) * stage.size();
    crate::pages::editor::focus_reticle(&ui.painter().with_clip_rect(seen), at, canvas.dragging_focus, canvas.focus);
}

#[allow(clippy::too_many_arguments)]
fn handle_stage_camera(
    ui: &mut Ui,
    stage: Rect,
    seen: Rect,
    state: &mut StateDto,
    canvas: &mut CanvasState,
    placement_per_frame: [f32; 2],
    ref_sheet_lift_per_view: f32,
    act: &mut CanvasActions,
) -> bool {
    if canvas.dragging_text || canvas.resizing_text {
        return false;
    }
    let resp = ui.interact(seen, Id::unique("ps-stage-camera"), Sense::click_and_drag());
    let shift = ui.input(|i| i.modifiers.shift);
    let secondary = ui.input(|i| i.pointer.secondary_down());

    if resp.double_clicked() {
        act.reset_framing = true;
        return resp.hovered();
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
                state.ref_sheet_lift = lifted(state.ref_sheet_lift, delta.y, stage.height(), ref_sheet_lift_per_view);
                act.render = Some(true);
            } else if canvas.turning_camera {
                (state.rotation_degrees, state.tilt_degrees) = turned(state.rotation_degrees, state.tilt_degrees, delta);
                act.render = Some(true);
            } else {
                state.framing_preset = None;
                state.placement = moved(state.placement, delta, stage.size(), placement_per_frame);
                act.render = Some(true);
            }
        }
    }

    if resp.drag_stopped() && canvas.dragging_camera {
        canvas.dragging_camera = false;
        canvas.turning_camera = false;
        act.render = Some(false);
    }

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
            // Full quality once the wheel rests (`live::Live::rest`).
            act.render = Some(true);
        }
    }

    let cursor = if canvas.dragging_camera {
        CursorIcon::Grabbing
    } else if shift {
        CursorIcon::AllScroll
    } else {
        CursorIcon::Grab
    };
    let hovered = resp.hovered();
    let _ = resp.on_hover_cursor(cursor);
    hovered
}

// The drags on the preview, in the Toolkit engine's terms (`PhotoshootService.ConfigureCamera`, `PhotoshootPanel.MoveBy`/`TurnBy`,
// `PhotoshootPanel.RefSheet`): the avatar is grabbed and follows the pointer. A placement pans the camera the other way, so a
// greater `placement.x` shows the avatar further right and a greater `placement.y` higher; the ref sheet's lift adds to the views'
// `placement.y`. Batch 1213: N4N0 had both pans and the lift the other way round, so the avatar went against the mouse.

/// The placement after a drag of `delta` points on a stage of `stage` points: the avatar moves with the pointer.
pub(super) fn moved(placement: [f32; 2], delta: Vec2, stage: Vec2, per_frame: [f32; 2]) -> [f32; 2] {
    let sx = if per_frame[0].abs() > 1e-4 { per_frame[0] } else { 1.0 };
    let sy = if per_frame[1].abs() > 1e-4 { per_frame[1] } else { 1.0 };
    [
        (placement[0] + delta.x / stage.x.max(1.0) * sx).clamp(-MAX_PLACEMENT, MAX_PLACEMENT),
        (placement[1] - delta.y / stage.y.max(1.0) * sy).clamp(-MAX_PLACEMENT, MAX_PLACEMENT),
    ]
}

/// The ref sheet's lift after a vertical drag of `dy` points on a stage `stage_h` high: the views move with the pointer.
pub(super) fn lifted(lift: f32, dy: f32, stage_h: f32, per_view: f32) -> f32 {
    let scale = if per_view > 0.001 { per_view } else { 1.0 };
    (lift - dy / stage_h.max(1.0) * scale).clamp(-MAX_PLACEMENT, MAX_PLACEMENT)
}

/// Yaw and tilt after a turning drag (Shift or the right button): the avatar's front, facing the camera, follows the pointer
/// (a positive yaw turns it to the left of the picture; a positive tilt brings its head towards the camera).
pub(super) fn turned(yaw: f32, tilt: f32, delta: Vec2) -> (f32, f32) {
    (wrap_degrees(yaw - delta.x * 0.5), (tilt + delta.y * 0.5).clamp(-MAX_TILT, MAX_TILT))
}

fn draw_framing_card(ui: &mut Ui, width: f32, compact: bool, state: &mut StateDto, act: &mut CanvasActions) {
    let card_h = framing_card_height(state.ref_sheet_open, compact);
    let (card, _) = ui.allocate_exact_size(vec2(width, card_h), Sense::hover());
    widgets::frame(ui.painter(), card, 14.0, theme::surface());
    ui.painter().rect_stroke(card, theme::radius(14.0), Stroke::new(1.0, theme::white(0.05)), StrokeKind::Inside);

    let inner = card.shrink2(vec2(14.0, 10.0));
    let mut cu = ui.new_child(
        UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::top_down(egui::Align::Min))
            .id_salt("ps-framing-card"),
    );
    cu.spacing_mut().item_spacing.y = 0.0;

    if state.ref_sheet_open {
        // Header row: Framing + Fit link (matches PhotoshootPanel.RefSheet.cs)
        let (hdr, _) = cu.allocate_exact_size(vec2(inner.width(), 22.0), Sense::hover());
        widgets::text(
            cu.painter(),
            pos2(hdr.left(), hdr.center().y),
            Align2::LEFT_CENTER,
            &Txt::new(orbiters_ui::retro::caps(tr("Framing")), 12.5).weight(weight::SEMIBOLD),
        );
        if draw_card_link(&mut cu, "ps-ref-fit", hdr, tr("Fit"), Some(tr("The whole body in every view, at one scale."))) {
            act.reset_framing = true;
        }

        cu.add_space(8.0);
        // Zoom ScrubDial (log2 scale 0.5×..4.0×, rest 1.00×)
        let (z_row, _) = cu.allocate_exact_size(vec2(inner.width(), 30.0), Sense::hover());
        let label_w = dial_label_width(&cu, &[tr("Zoom")]);
        let mut log2_z = state.ref_sheet_zoom.clamp(MIN_REFSHEET_ZOOM, MAX_REFSHEET_ZOOM).log2();
        let spec = ScrubDialSpec {
            label: tr("Zoom"),
            tooltip: Some(tr("Every view zooms together, so they keep one scale.")),
            min: MIN_REFSHEET_ZOOM.log2(),
            max: MAX_REFSHEET_ZOOM.log2(),
            rest: 0.0,
            tick: 0.1,
            major_every: 5,
            pixels_per_unit: 70.0,
            snap_range: 0.04,
            label_w,
            value_w: 52.0,
        };
        let (z_changed, z_drag) = draw_scrub_dial(&mut cu, "ps-ref-zoom-dial", z_row, &spec, &mut log2_z, |v| {
            format!("{:.2}×", 2.0_f32.powf(v))
        });
        if z_changed {
            state.ref_sheet_zoom = 2.0_f32.powf(log2_z).clamp(MIN_REFSHEET_ZOOM, MAX_REFSHEET_ZOOM);
            act.render = Some(z_drag);
        }

        cu.add_space(6.0);
        // Side view row: label + Faces left | Faces right segmented bar
        let (s_row, _) = cu.allocate_exact_size(vec2(inner.width(), 30.0), Sense::hover());
        widgets::text(
            cu.painter(),
            pos2(s_row.left(), s_row.center().y),
            Align2::LEFT_CENTER,
            &Txt::new(tr("Side view"), 11.5).color(theme::fg_2()),
        );
        let seg_w = 186.0_f32.min(inner.width() * 0.62);
        let seg_r = Rect::from_min_size(pos2(s_row.right() - seg_w, s_row.top()), vec2(seg_w, 30.0));
        let mut side_sel = Some(state.ref_sheet_side_faces_right);
        let side_opts = [
            BarOption { value: false, label: tr("Faces left"), hint: None, dot: false },
            BarOption { value: true, label: tr("Faces right"), hint: None, dot: false },
        ];
        if draw_segmented_bar(&mut cu, "ps-ref-side", seg_r, &mut side_sel, &side_opts) {
            if let Some(v) = side_sel {
                state.ref_sheet_side_faces_right = v;
                act.render = Some(false);
            }
        }

        cu.add_space(6.0);
        draw_framing_tip(&mut cu, inner.width(), tr("On the sheet: drag up or down to move, scroll to zoom, double-click to fit"));
        return;
    }

    // ---- Thumbnail mode Framing card (exact match to PhotoshootPanel.Framing.cs) ----

    // 1. Header: "Framing" on left, "Reset" link on right.
    let (hdr, _) = cu.allocate_exact_size(vec2(inner.width(), 22.0), Sense::hover());
    widgets::text(
        cu.painter(),
        pos2(hdr.left(), hdr.center().y),
        Align2::LEFT_CENTER,
        &Txt::new(orbiters_ui::retro::caps(tr("Framing")), 12.5).weight(weight::SEMIBOLD),
    );
    if draw_card_link(&mut cu, "ps-reset-framing", hdr, tr("Reset"), Some(tr("Default zoom, centered, facing the camera."))) {
        act.reset_framing = true;
    }

    cu.add_space(6.0);

    // 2. Full-width Presets segmented bar: Portrait | Half body | Full body.
    let (pre_r, _) = cu.allocate_exact_size(vec2(inner.width(), 30.0), Sense::hover());
    let mut active_preset: Option<&'static str> = state.framing_preset.as_deref().and_then(|p| {
        if p.eq_ignore_ascii_case("Portrait") {
            Some("Portrait") // i18n: not shown (protocol preset key)
        } else if p.eq_ignore_ascii_case("HalfBody") {
            Some("HalfBody") // i18n: not shown (protocol preset key)
        } else if p.eq_ignore_ascii_case("FullBody") {
            Some("FullBody") // i18n: not shown (protocol preset key)
        } else {
            None
        }
    });
    let preset_opts = [
        BarOption {
            value: "Portrait", // i18n: not shown (protocol preset key)
            label: tr_ctx("photoshoot-framing", "Portrait"),
            hint: Some(tr("Head and shoulders.")),
            dot: false,
        },
        BarOption {
            value: "HalfBody", // i18n: not shown (protocol preset key)
            label: tr("Half body"),
            hint: Some(tr("Down to the hips.")),
            dot: false,
        },
        BarOption {
            value: "FullBody", // i18n: not shown (protocol preset key)
            label: tr("Full body"),
            hint: Some(tr("The whole avatar.")),
            dot: false,
        },
    ];
    if draw_segmented_bar(&mut cu, "ps-framing-presets", pre_r, &mut active_preset, &preset_opts) {
        if let Some(key) = active_preset {
            act.apply_preset = Some(key);
        }
    }

    cu.add_space(8.0);

    // 3. Framing body: OrbitSphere + readout on left; Zoom ScrubDial + Look switch + Look ScrubDial on right.
    let ball_d = if compact { 86.0 } else { 102.0 };
    let body_h = ball_d + 18.0;
    let (body, _) = cu.allocate_exact_size(vec2(inner.width(), body_h), Sense::hover());

    let ball_r = Rect::from_min_size(pos2(body.left() + 2.0, body.top()), vec2(ball_d, ball_d));
    let readout_pos = pos2(ball_r.center().x, ball_r.bottom() + 10.0);
    let orb = draw_orbit_sphere(&mut cu, ball_r, readout_pos, &mut state.rotation_degrees, &mut state.tilt_degrees, MAX_TILT);
    if orb.began {
        act.begin_turn = true;
    }
    if orb.reset {
        act.render = Some(false);
    } else if orb.changed {
        act.render = Some(orb.dragging);
    }

    // Right controls stack vertically centered beside the sphere.
    let rx = ball_r.right() + 14.0;
    let rw = (body.right() - rx).max(140.0);
    let row_h = if compact { 28.0 } else { 32.0 };
    let stack_h = row_h * 3.0;
    let sy0 = body.center().y - stack_h * 0.5;
    let look_dial_label = tr_ctx("photoshoot-gaze", "Look");
    let label_w = dial_label_width(&cu, &[tr("Zoom"), look_dial_label]);
    let val_w = 58.0;

    // 3a. Zoom ScrubDial (log2 scale, default 1.35×)
    let zoom_r = Rect::from_min_size(pos2(rx, sy0), vec2(rw, row_h));
    let mut log2_zoom = state.zoom.clamp(MIN_ZOOM, MAX_ZOOM).log2();
    let zoom_spec = ScrubDialSpec {
        label: tr("Zoom"),
        tooltip: Some(tr("Drag left or right to zoom; double-click for default zoom.")),
        min: MIN_ZOOM.log2(),
        max: MAX_ZOOM.log2(),
        rest: DEFAULT_ZOOM.log2(),
        tick: 0.1,
        major_every: 5,
        pixels_per_unit: 70.0,
        snap_range: 0.04,
        label_w,
        value_w: val_w,
    };
    let (z_changed, z_dragging) = draw_scrub_dial(&mut cu, "ps-zoom-dial", zoom_r, &zoom_spec, &mut log2_zoom, |v| {
        format!("{:.2}×", 2.0_f32.powf(v))
    });
    if z_changed {
        state.framing_preset = None;
        state.zoom = 2.0_f32.powf(log2_zoom).clamp(MIN_ZOOM, MAX_ZOOM);
        act.render = Some(z_dragging);
    }

    // 3b. Look at the camera switch row
    let look_row = Rect::from_min_size(pos2(rx, sy0 + row_h), vec2(rw, row_h));
    widgets::text_truncated(
        cu.painter(),
        pos2(look_row.left(), look_row.center().y),
        Align2::LEFT_CENTER,
        &Txt::new(tr("Look at the camera"), 11.5).color(theme::fg_2()),
        (rw - 44.0).max(40.0),
    );
    let sw_r = Rect::from_min_size(pos2(look_row.right() - 36.0, look_row.top()), vec2(36.0, row_h));
    // What the switch does is said on hover, as in My Avatar (no extra line under it).
    let label_r = Rect::from_min_max(look_row.min, pos2(sw_r.left() - 4.0, look_row.bottom()));
    cu.interact(label_r, Id::new("ps-look-label"), Sense::hover())
        .on_hover_text(tr("Turn on to steer the avatar's head and eyes toward the lens."));
    if draw_compact_toggle(&mut cu, "ps-look-toggle", sw_r, &mut state.look_at_camera, true) {
        act.render = Some(false);
    }

    // 3c. Look ScrubDial (Head <-> Eyes balance, shown when Look at the camera is on)
    let bal_row = Rect::from_min_size(pos2(rx, sy0 + row_h * 2.0), vec2(rw, row_h));
    if state.look_at_camera {
        let mut eyes_pct = (state.look_with_eyes * 100.0).clamp(0.0, 100.0);
        let look_spec = ScrubDialSpec {
            label: look_dial_label,
            tooltip: Some(tr("Splits the turn between the head (left) and the eyes (right).")),
            min: 0.0,
            max: 100.0,
            rest: 50.0,
            tick: 10.0,
            major_every: 5,
            pixels_per_unit: 2.4,
            snap_range: 3.0,
            label_w,
            value_w: val_w,
        };
        let (b_changed, b_dragging) = draw_scrub_dial(&mut cu, "ps-look-dial", bal_row, &look_spec, &mut eyes_pct, |v| {
            format_look_balance(v)
        });
        if b_changed {
            state.look_with_eyes = (eyes_pct / 100.0).clamp(0.0, 1.0);
            act.render = Some(b_dragging);
        }
    }

    cu.add_space(4.0);
    draw_framing_tip(&mut cu, inner.width(), tr("On the preview: drag to move, scroll to zoom, Shift-drag to turn and tilt"));
}

/// Subtle pill link button in card headers (My Avatar's `.ps-link`, e.g. `Reset` / `Fit`).
pub(super) fn draw_card_link(
    ui: &mut Ui,
    salt: impl egui::AsIdSalt,
    header: Rect,
    label: &str,
    tooltip: Option<&str>,
) -> bool {
    let txt = Txt::new(orbiters_ui::retro::caps(label), 11.0).weight(weight::MEDIUM);
    let w = widgets::text_size(ui, &txt).x + 16.0;
    let r = Rect::from_min_size(pos2(header.right() - w, header.center().y - 11.0), vec2(w, 22.0));
    let id = ui.scope_id().with(salt);
    let mut resp = ui.interact(r, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    if let Some(t) = tooltip {
        resp = resp.on_hover_text(t);
    }
    let hover = anim::toggle(ui.ctx(), id.with("h"), resp.hovered(), Spring::SNAPPY);
    if hover > 0.02 {
        ui.painter().rect_filled(r, theme::radius(11.0), theme::white(0.08 * hover));
    }
    let color = theme::mix(theme::fg_3(), Color32::WHITE, hover);
    widgets::text(ui.painter(), r.center(), Align2::CENTER_CENTER, &txt.color(color));
    widgets::activated(&resp)
}

fn draw_framing_tip(ui: &mut Ui, w: f32, tip: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(w, 14.0), Sense::hover());
    let drawn = widgets::text_truncated(
        ui.painter(),
        pos2(r.left() + 2.0, r.center().y),
        Align2::LEFT_CENTER,
        &Txt::new(tip, 10.5).color(theme::fg_3()),
        w - 4.0,
    );
    if widgets::text_size(ui, &Txt::new(tip, 10.5)).x > w - 4.0 {
        let _ = ui.interact(drawn, ui.scope_id().with("ps-framing-tip"), Sense::hover()).on_hover_text(tip);
    }
}

fn dial_label_width(ui: &Ui, labels: &[&str]) -> f32 {
    let widest = labels
        .iter()
        .map(|l| widgets::text_size(ui, &Txt::new(*l, 11.5)).x + 10.0)
        .fold(44.0_f32, f32::max);
    widest.min(84.0)
}

fn format_look_balance(pct: f32) -> String {
    if pct < 0.5 {
        tr("Head").into()
    } else if pct > 99.5 {
        tr("Eyes").into()
    } else {
        tr!("Eyes {pct}%", pct = pct.round() as i32)
    }
}

/// The longest run of `hint`'s leading " · " parts that `fits`; the first part alone when none does (it is then cut).
fn fitting_parts(hint: &str, fits: impl Fn(&str) -> bool) -> String {
    let parts: Vec<&str> = hint.split(" · ").collect();
    (1..=parts.len())
        .rev()
        .map(|n| parts[..n].join(" · "))
        .find(|s| fits(s))
        .unwrap_or_else(|| parts[0].to_string())
}

#[cfg(test)]
mod drag_tests {
    use super::{lifted, moved, true_aspect, turned};
    use egui::{pos2, vec2, Rect};

    /// Batch 1213: a 4:3 picture on the ref sheet's 16:9 stage was stretched sideways; it is drawn at its own aspect, and a 16:9
    /// one fills the stage.
    #[test]
    fn a_picture_is_never_stretched_on_the_stage() {
        let stage = Rect::from_min_size(pos2(10.0, 20.0), vec2(512.0, 288.0));
        let (_, at) = true_aspect(stage, vec2(960.0, 540.0));
        assert_eq!(at, stage, "16:9 on 16:9 fills");
        let (_, at) = true_aspect(stage, vec2(512.0, 384.0));
        assert!((at.width() / at.height() - 4.0 / 3.0).abs() < 1e-3, "4:3 stays 4:3: {at:?}");
        assert_eq!(at.center(), stage.center());
        assert!(stage.contains_rect(at));
    }

    /// The Toolkit engine's camera (`PhotoshootService.ConfigureCamera`): the camera looks along -Z, so screen right is world -X,
    /// and a placement moves the look point by `-right * x - up * y`. Where a point of the avatar at the target lands on the
    /// picture, in frame widths and heights (right and up positive), for a placement.
    fn on_screen(placement: [f32; 2]) -> (f32, f32) {
        let right = [-1.0_f32, 0.0, 0.0];
        let look = [-right[0] * placement[0], -placement[1]];
        // The avatar's point relative to the look point, read along the camera's right and up.
        let rel = [0.0 - look[0], 0.0 - look[1]];
        (rel[0] * right[0], rel[1])
    }

    /// Batch 1213, the owner: "the drag direction is inverted compared to the mouse direction". A drag right and down moves the
    /// avatar right and down on the picture, whatever the scale the player gives.
    #[test]
    fn the_avatar_follows_the_pointer_when_dragged() {
        let stage = vec2(400.0, 300.0);
        for per_frame in [[0.8, 0.6], [1.25, 1.25], [0.0, 0.0]] {
            let before = on_screen([0.0, 0.0]);
            let after = on_screen(moved([0.0, 0.0], vec2(40.0, 30.0), stage, per_frame));
            assert!(after.0 > before.0, "a drag right moves the avatar right ({per_frame:?})");
            assert!(after.1 < before.1, "a drag down moves the avatar down ({per_frame:?})");
            let back = moved(moved([0.3, -0.2], vec2(40.0, 30.0), stage, per_frame), vec2(-40.0, -30.0), stage, per_frame);
            assert!((back[0] - 0.3).abs() < 1e-5 && (back[1] + 0.2).abs() < 1e-5, "the way back undoes it");
        }
        // As the Toolkit's own panel does it (`MoveBy`: `+dx / w * perFrame.x`, `-dy / h * perFrame.y`).
        assert_eq!(moved([0.0, 0.0], vec2(100.0, 75.0), vec2(400.0, 300.0), [0.8, 0.6]), [0.2, -0.15]);
        assert_eq!(moved([1.9, -1.9], vec2(400.0, 300.0), vec2(400.0, 300.0), [1.0, 1.0]), [2.0, -2.0], "held to the engine's range");
    }

    /// The ref sheet's lift is added to the views' `placement.y`: a drag down moves the views down (the Toolkit's
    /// `RefSheetLift -= pixels / viewHeight * perView`).
    #[test]
    fn the_ref_sheet_follows_the_pointer_up_and_down() {
        assert!(on_screen([0.0, lifted(0.0, 30.0, 300.0, 1.0)]).1 < 0.0, "a drag down moves the views down");
        assert!((lifted(0.0, 30.0, 300.0, 2.0) + 0.2).abs() < 1e-6);
        assert!((lifted(0.0, -30.0, 300.0, 0.0) - 0.1).abs() < 1e-6, "no scale given: one view per stage height");
    }

    /// Turning (Shift-drag or the right button) was already the right way: the front of the avatar, facing the camera, goes with
    /// the pointer. A positive yaw (`AngleAxis(yaw, up)`) carries the front (+Z) to +X, the picture's left.
    #[test]
    fn turning_keeps_the_front_under_the_pointer() {
        let (yaw, tilt) = turned(0.0, 0.0, vec2(20.0, 10.0));
        let front_x_on_screen = -(yaw.to_radians().sin());
        assert!(front_x_on_screen > 0.0, "a drag right turns the front to the right of the picture");
        assert!(tilt > 0.0, "a drag down tilts the head towards the camera (`AngleAxis(tilt, right)` takes +Z down)");
    }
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

    /// Batch 1234: on VRChat's card the picture is still the live one: dragged, zoomed and its focus dot moved by the whole
    /// picture's measure where the card shows it, untouched from the card's words; the picture alone takes the same height.
    #[test]
    fn the_picture_is_handled_on_vrchats_card() {
        use super::{show_stage_and_framing, vrc_card, CanvasState, FOCUS_POINT};
        use egui::{pos2, vec2, Event, Modifiers, PointerButton, Pos2, Rect};
        const BODY: f32 = 620.0;
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let mut state = orbiters_projects::photoshoot::StateDto { zoom: 1.0, ..Default::default() };
        let mut canvas = CanvasState::default();
        let mut time = 0.0;
        let mut frame = |state: &mut orbiters_projects::photoshoot::StateDto, canvas: &mut CanvasState, events: Vec<Event>| {
            time += 1.0 / 60.0;
            let input = egui::RawInput { time: Some(time), screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(506.0, BODY))), events, ..Default::default() };
            let mut said = None;
            let mut out = ctx.run_ui(input, |ui| {
                let at = ui.max_rect().min;
                let tex = ui.ctx().load_texture("t", egui::ColorImage::filled([12, 9], egui::Color32::RED), Default::default());
                let act = show_stage_and_framing(ui, state, canvas, Some(&tex), None, &vrc_card::About::default(), [1.0, 1.0], 1.0, None, false, false, BODY);
                said = Some((at, act));
            });
            out.textures_delta.clear();
            said.unwrap()
        };
        let (at, act) = frame(&mut state, &mut canvas, vec![]);
        let stage = Rect::from_min_size(at, vec2(506.0 - 2.0 * at.x, 350.0));
        let card = vrc_card::places(stage);
        assert!((act.stage.unwrap() - card.picture.size()).length() < 0.5, "asked at the size it is shown: {:?}", act.stage);
        let mut drag = |state: &mut _, canvas: &mut _, from: Pos2, by: egui::Vec2| {
            let press = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            frame(state, canvas, vec![Event::PointerMoved(from)]);
            frame(state, canvas, vec![press(from, true)]);
            frame(state, canvas, vec![Event::PointerMoved(from + by * 0.5)]);
            frame(state, canvas, vec![Event::PointerMoved(from + by)]);
            frame(state, canvas, vec![press(from + by, false)]);
        };
        drag(&mut state, &mut canvas, card.media.center(), vec2(card.picture.width() * 0.2, 0.0));
        assert!((state.placement[0] - 0.2).abs() < 0.01, "a fifth of the picture: {:?}", state.placement);
        let kept = state.placement;
        drag(&mut state, &mut canvas, card.media.center_bottom() + vec2(0.0, 40.0), vec2(30.0, 0.0));
        assert_eq!(state.placement, kept, "the name is not the picture");

        // The focus dot follows the pointer, and stays in the part the card shows.
        canvas.effects_tab = true;
        state.effects.depth_of_field.on = true;
        state.effects.lens = Some(orbiters_projects::photoshoot::LensDto { focus: FOCUS_POINT, point: [0.5, 0.5], ..Default::default() });
        drag(&mut state, &mut canvas, card.media.center(), vec2(card.picture.width() * 0.1, 0.0));
        let point = state.effects.lens.as_ref().unwrap().point;
        assert!((point[0] - 0.6).abs() < 0.01 && (point[1] - 0.5).abs() < 0.01, "{point:?}");
        drag(&mut state, &mut canvas, card.picture.min + vec2(point[0], point[1]) * card.picture.size(), vec2(0.0, 400.0));
        let low = state.effects.lens.as_ref().unwrap().point[1];
        assert!(low < 0.89 && low > 0.8, "still in sight: {low}");
        assert_eq!(state.placement, kept, "the dot, not the camera");

        // Alone, the picture is whole, larger and as high as the card's stage.
        canvas.plain = true;
        let (_, act) = frame(&mut state, &mut canvas, vec![]);
        assert!((act.stage.unwrap().y - stage.height()).abs() < 0.5, "{:?}", act.stage);
    }
}
