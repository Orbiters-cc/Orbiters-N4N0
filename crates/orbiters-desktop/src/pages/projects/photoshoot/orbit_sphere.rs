//! Orbiters Toolkit / My Avatar custom studio controls expressed in egui:
//! - `draw_orbit_sphere`: 3D-shaded turning trackball globe with latitude/longitude wireframe, green equator,
//!   glowing facing dot, top-of-head marker, snap-to-zero, arrow-key stepping, and readout (`OrbitSphere.cs`).
//! - `draw_scrub_dial`: physical ruler dial whose ticks slide under a fixed green center needle (`ScrubDial.cs`).
//! - `draw_segmented_bar`: full-width proportional segmented control with sliding pill (`segmented-control.uss`).
//! - `draw_compact_toggle`: slim pill switch for compact rows like Effects (`toggle-switch.uss`).
//! - `draw_effect_slider`: clean inline slider with optional centered zero mark for signed effects (`PhotoshootSlider.cs`).

use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, Id, Key, Mesh, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui,
};
use orbiters_i18n::tr;
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{retro, widgets};
use std::f32::consts::TAU;

// ---- OrbitSphere (port of Orbiters.Toolkit.Editor.OrbitSphere) ----------------------------------

const ORBIT_DEG_PER_PX: f32 = 0.6;
const ORBIT_SNAP_DEG: f32 = 2.0;
const ORBIT_KEY_STEP_DEG: f32 = 5.0;

/// Outcome of one frame of `OrbitSphere` interaction.
#[derive(Default)]
pub(super) struct OrbitSphereEvent {
    pub began: bool,
    pub changed: bool,
    pub dragging: bool,
    pub reset: bool,
}

/// Draws My Avatar's 3D-shaded turning `OrbitSphere` inside `ball_rect` and its readout directly beneath it.
pub(super) fn draw_orbit_sphere(
    ui: &mut Ui,
    ball_rect: Rect,
    readout_center: Pos2,
    yaw: &mut f32,
    tilt: &mut f32,
    max_tilt: f32,
) -> OrbitSphereEvent {
    let mut ev = OrbitSphereEvent::default();
    let id = Id::unique("ps-orbit-sphere");
    let resp = ui
        .interact(ball_rect, id, Sense::click_and_drag())
        .on_hover_cursor(if ui.input(|i| i.pointer.primary_down()) { CursorIcon::Grabbing } else { CursorIcon::Grab })
        .on_hover_text(tr(
            "Drag to turn the avatar, up and down to tilt it. Double-click to face the camera again.",
        ));

    if resp.double_clicked() {
        *yaw = 0.0;
        *tilt = 0.0;
        ev.reset = true;
    } else {
        if resp.drag_started() {
            resp.request_focus();
            ev.began = true;
        }
        if resp.dragged() {
            let d = resp.drag_delta();
            if d.length_sq() > 0.001 {
                let next_yaw = snap_angle(wrap_degrees(*yaw - d.x * ORBIT_DEG_PER_PX));
                let next_tilt = snap_angle((*tilt + d.y * ORBIT_DEG_PER_PX).clamp(-max_tilt, max_tilt));
                if (next_yaw - *yaw).abs() > 1e-4 || (next_tilt - *tilt).abs() > 1e-4 {
                    *yaw = next_yaw;
                    *tilt = next_tilt;
                    ev.changed = true;
                }
            }
            ev.dragging = true;
        }
        if resp.drag_stopped() {
            ev.changed = true;
            ev.dragging = false;
        }
        if resp.has_focus() {
            let (mut ny, mut nt, mut key_hit) = (*yaw, *tilt, false);
            ui.input(|i| {
                if i.key_pressed(Key::ArrowLeft) {
                    ny += ORBIT_KEY_STEP_DEG;
                    key_hit = true;
                }
                if i.key_pressed(Key::ArrowRight) {
                    ny -= ORBIT_KEY_STEP_DEG;
                    key_hit = true;
                }
                if i.key_pressed(Key::ArrowUp) {
                    nt -= ORBIT_KEY_STEP_DEG;
                    key_hit = true;
                }
                if i.key_pressed(Key::ArrowDown) {
                    nt += ORBIT_KEY_STEP_DEG;
                    key_hit = true;
                }
            });
            if key_hit {
                ev.began = true;
                *yaw = snap_angle(wrap_degrees(ny));
                *tilt = snap_angle(nt.clamp(-max_tilt, max_tilt));
                ev.changed = true;
            }
        }
    }

    let hover = anim::toggle(ui.ctx(), id.with("h"), resp.hovered(), Spring::SNAPPY);
    let active = anim::toggle(ui.ctx(), id.with("a"), resp.dragged(), Spring::SNAPPY);
    let scale = 1.0 + 0.03 * hover + 0.02 * active;
    let center = ball_rect.center();
    let radius = (ball_rect.width().min(ball_rect.height()) * 0.5 - 1.5) * scale;

    if radius > 4.0 {
        let p = ui.painter();
        // 1. Lambert + rim-lit 3D sphere mesh (exact match to OrbitSphere.DrawShading).
        paint_sphere_shading(p, center, radius);

        // 2. Rotating meridians (every 30°) and parallels (-60°..+60°), split by front/back hemisphere.
        let (yaw_r, tilt_r) = (yaw.to_radians(), tilt.to_radians());
        let project = |pt: [f32; 3]| -> [f32; 3] { orbit_view(pt, yaw_r, tilt_r) };

        let mut back = Vec::with_capacity(288);
        let mut front = Vec::with_capacity(288);
        let mut equator_front = Vec::with_capacity(48);

        let mut push_seg = |a: [f32; 3], b: [f32; 3], is_eq: bool| {
            let va = project(a);
            let vb = project(b);
            let pa = pos2(center.x + va[0] * radius, center.y + va[1] * radius);
            let pb = pos2(center.x + vb[0] * radius, center.y + vb[1] * radius);
            if va[2] + vb[2] >= 0.0 {
                if is_eq {
                    equator_front.push([pa, pb]);
                } else {
                    front.push([pa, pb]);
                }
            } else {
                back.push([pa, pb]);
            }
        };

        const STEPS: usize = 48;
        for m in 0..6 {
            let lon = (m as f32 * 30.0).to_radians();
            let (slon, clon) = lon.sin_cos();
            for i in 0..STEPS {
                let a0 = i as f32 * TAU / STEPS as f32;
                let a1 = (i + 1) as f32 * TAU / STEPS as f32;
                let (s0, c0) = a0.sin_cos();
                let (s1, c1) = a1.sin_cos();
                push_seg([c0 * slon, s0, c0 * clon], [c1 * slon, s1, c1 * clon], false);
            }
        }
        for lat_deg in [-60.0_f32, -30.0, 0.0, 30.0, 60.0] {
            let lat = lat_deg.to_radians();
            let (y, r) = lat.sin_cos();
            let is_eq = lat_deg == 0.0;
            for i in 0..STEPS {
                let a0 = i as f32 * TAU / STEPS as f32;
                let a1 = (i + 1) as f32 * TAU / STEPS as f32;
                let (s0, c0) = a0.sin_cos();
                let (s1, c1) = a1.sin_cos();
                push_seg([s0 * r, y, c0 * r], [s1 * r, y, c1 * r], is_eq);
            }
        }

        let accent = theme::accent();
        let back_stroke = Stroke::new(1.0, theme::white(0.05));
        let front_stroke = Stroke::new(1.0, theme::white(0.16));
        let eq_stroke = Stroke::new(1.4, theme::alpha(accent, 0.55));
        for seg in back {
            p.line_segment(seg, back_stroke);
        }
        for seg in front {
            p.line_segment(seg, front_stroke);
        }
        for seg in equator_front {
            p.line_segment(seg, eq_stroke);
        }

        // Subtle outer hairline to keep the sphere edge crisp on dark surfaces.
        p.circle_stroke(
            center,
            radius,
            Stroke::new(1.0, theme::mix(theme::white(0.08), theme::alpha(accent, 0.45), active)),
        );

        // 3. Facing dot (Vector3.forward): glowing green dot, dimmed when facing away.
        let facing = project([0.0, 0.0, 1.0]);
        let dot = pos2(center.x + facing[0] * radius * 0.98, center.y + facing[1] * radius * 0.98);
        let alpha = if facing[2] > -0.05 { 1.0 } else { 0.3 };
        p.circle_filled(dot, 9.0, theme::alpha(accent, 0.22 * alpha));
        p.circle_filled(dot, 4.2, theme::alpha(accent, alpha));

        // 4. Top-of-head dot (Vector3.up): white dot when on the visible hemisphere so tilt reads at a glance.
        let top = project([0.0, 1.0, 0.0]);
        if top[2] > -0.05 {
            let tp = pos2(center.x + top[0] * radius * 0.98, center.y + top[1] * radius * 0.98);
            p.circle_filled(tp, 2.4, theme::white(0.75));
        }
    }

    // Readout directly underneath the sphere (exact My Avatar format).
    let readout = format_orbit_readout(*yaw, *tilt);
    widgets::text(
        ui.painter(),
        readout_center,
        Align2::CENTER_CENTER,
        &Txt::new(readout, 11.0).color(theme::fg()),
    );

    ev
}

/// Formats yaw and tilt exactly as `OrbitSphere.UpdateReadout`: `"0°"` when level, `"65° · tilt 11°"` when tilted.
pub(super) fn format_orbit_readout(yaw: f32, tilt: f32) -> String {
    let y = yaw.round() as i32;
    let t = tilt.round() as i32;
    if tilt.abs() < 0.5 {
        format!("{y}°")
    } else {
        tr!("{yaw}° · tilt {tilt}°", yaw = y, tilt = t)
    }
}

/// Unity's `OrbitSphere.View`: rotates `pt` by `AngleAxis(tilt, right) * AngleAxis(yaw, up)`, then maps to screen `(x right, y down, z front)`.
pub(super) fn orbit_view(pt: [f32; 3], yaw_rad: f32, tilt_rad: f32) -> [f32; 3] {
    let (sy, cy) = yaw_rad.sin_cos();
    let (st, ct) = tilt_rad.sin_cos();
    // 1. Rotate around +Y (left-handed): x' = x*cy + z*sy, y' = y, z' = -x*sy + z*cy
    let x1 = pt[0] * cy + pt[2] * sy;
    let y1 = pt[1];
    let z1 = -pt[0] * sy + pt[2] * cy;
    // 2. Rotate around +X (left-handed): x'' = x', y'' = y'*ct - z'*st, z'' = y'*st + z'*ct
    let x2 = x1;
    let y2 = y1 * ct - z1 * st;
    let z2 = y1 * st + z1 * ct;
    [-x2, -y2, z2]
}

fn paint_sphere_shading(p: &egui::Painter, center: Pos2, radius: f32) {
    const RINGS: usize = 10;
    const SEGS: usize = 64;
    let l_len = (0.45_f32 * 0.45 + 0.55 * 0.55 + 0.7 * 0.7).sqrt();
    let light = [-0.45 / l_len, -0.55 / l_len, 0.7 / l_len];

    let shade = |px: f32, py: f32| -> Color32 {
        let z = (1.0 - (px * px + py * py)).max(0.0).sqrt();
        let lambert = (px * light[0] + py * light[1] + z * light[2]).max(0.0);
        let rim = (1.0 - z).powi(3);
        let v = (0.085 + (0.26 - 0.085) * lambert + rim * 0.05).clamp(0.0, 1.0);
        Color32::from_rgb(
            (v * 255.0).round() as u8,
            ((v * 1.02).min(1.0) * 255.0).round() as u8,
            ((v * 1.06).min(1.0) * 255.0).round() as u8,
        )
    };

    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, shade(0.0, 0.0));
    for r in 0..RINGS {
        let t = (r + 1) as f32 / RINGS as f32;
        for s in 0..SEGS {
            let a = s as f32 * TAU / SEGS as f32;
            let (sa, ca) = a.sin_cos();
            let px = ca * t;
            let py = sa * t;
            mesh.colored_vertex(pos2(center.x + px * radius, center.y + py * radius), shade(px, py));
        }
    }
    for s in 0..SEGS {
        let n = (s + 1) % SEGS;
        mesh.add_triangle(0, (1 + s) as u32, (1 + n) as u32);
    }
    for r in 1..RINGS {
        for s in 0..SEGS {
            let n = (s + 1) % SEGS;
            let a = (1 + (r - 1) * SEGS + s) as u32;
            let b = (1 + (r - 1) * SEGS + n) as u32;
            let c = (1 + r * SEGS + s) as u32;
            let d = (1 + r * SEGS + n) as u32;
            mesh.add_triangle(a, c, d);
            mesh.add_triangle(a, d, b);
        }
    }
    p.add(Shape::mesh(mesh));
}

fn snap_angle(deg: f32) -> f32 {
    if deg.abs() < ORBIT_SNAP_DEG { 0.0 } else { deg }
}

pub(super) fn wrap_degrees(mut deg: f32) -> f32 {
    while deg > 180.0 {
        deg -= 360.0;
    }
    while deg < -180.0 {
        deg += 360.0;
    }
    deg
}

// ---- ScrubDial (port of Orbiters.Toolkit.Editor.ScrubDial) --------------------------------------

pub(super) struct ScrubDialSpec<'a> {
    pub label: &'a str,
    pub tooltip: Option<&'a str>,
    pub min: f32,
    pub max: f32,
    pub rest: f32,
    pub tick: f32,
    pub major_every: i32,
    pub pixels_per_unit: f32,
    pub snap_range: f32,
    pub label_w: f32,
    pub value_w: f32,
}

/// Draws My Avatar's physical ruler scrub dial: ticks slide under a fixed green center needle,
/// snapping at `rest` and resetting on double-click. Returns `(changed, still_dragging)`.
pub(super) fn draw_scrub_dial(
    ui: &mut Ui,
    id_salt: impl egui::AsIdSalt,
    rect: Rect,
    spec: &ScrubDialSpec<'_>,
    value: &mut f32,
    format: impl Fn(f32) -> String,
) -> (bool, bool) {
    let id = ui.scope_id().with(id_salt);
    let strip = Rect::from_min_max(
        pos2(rect.left() + spec.label_w, rect.center().y - 13.5),
        pos2((rect.right() - spec.value_w).max(rect.left() + spec.label_w + 56.0), rect.center().y + 13.5),
    );

    let mut resp = ui.interact(strip, id, Sense::click_and_drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
    if let Some(tip) = spec.tooltip {
        resp = resp.on_hover_text(tip);
    }

    let mut changed = false;
    let dragging = resp.dragged();
    let start_id = id.with("drag-start");

    if resp.double_clicked() {
        if (*value - spec.rest).abs() > 1e-4 {
            *value = spec.rest;
            changed = true;
        }
    } else {
        if resp.drag_started() {
            resp.request_focus();
            if let Some(ptr) = resp.interact_pointer_pos() {
                ui.ctx().data_mut(|d| d.insert_temp(start_id, (ptr.x, *value)));
            }
        }
        if resp.dragged() {
            if let (Some(ptr), Some((sx, sv))) = (
                resp.interact_pointer_pos(),
                ui.ctx().data(|d| d.get_temp::<(f32, f32)>(start_id)),
            ) {
                let mut raw = (sv - (ptr.x - sx) / spec.pixels_per_unit).clamp(spec.min, spec.max);
                if (raw - spec.rest).abs() < spec.snap_range {
                    raw = spec.rest;
                }
                if (raw - *value).abs() > 1e-4 {
                    *value = raw;
                    changed = true;
                }
            }
        }
        if resp.drag_stopped() {
            changed = true;
        }
        if resp.has_focus() {
            let mut next = *value;
            let mut hit = false;
            ui.input(|i| {
                let step = if i.modifiers.shift { spec.tick * spec.major_every as f32 } else { spec.tick };
                if i.key_pressed(Key::ArrowLeft) {
                    next = (*value - step).clamp(spec.min, spec.max);
                    hit = true;
                } else if i.key_pressed(Key::ArrowRight) {
                    next = (*value + step).clamp(spec.min, spec.max);
                    hit = true;
                } else if i.key_pressed(Key::Home) {
                    next = spec.rest;
                    hit = true;
                }
            });
            if hit && (next - *value).abs() > 1e-4 {
                *value = next;
                changed = true;
            }
        }
    }

    let hover = anim::toggle(ui.ctx(), id.with("h"), resp.hovered() || resp.has_focus(), Spring::SNAPPY);
    let active = anim::toggle(ui.ctx(), id.with("a"), dragging, Spring::SNAPPY);

    let p = ui.painter().clone();
    // Left label
    widgets::text_truncated(
        &p,
        pos2(rect.left(), rect.center().y),
        Align2::LEFT_CENTER,
        &Txt::new(spec.label, 11.5).color(theme::fg_2()),
        (spec.label_w - 6.0).max(20.0),
    );

    // Recessed ruler strip (`#1a1a1a` -> `#161616` when active)
    let bg = theme::mix(theme::ink_900(), theme::ink_950(), active);
    let border = if active > 0.05 {
        theme::mix(theme::white(0.14), theme::alpha(theme::accent(), 0.55), active)
    } else {
        theme::mix(theme::white(0.05), theme::white(0.14), hover)
    };
    p.rect_filled(strip, theme::radius(9.0), bg);
    p.rect_stroke(strip, theme::radius(9.0), Stroke::new(1.0, border), StrokeKind::Inside);

    // Sliding ticks fading toward both ends (exact match to ScrubDial.DrawTicks)
    let clip = p.with_clip_rect(strip.shrink(1.5));
    let centre_x = strip.center().x;
    let half_w = strip.width() * 0.5;
    let first = (spec.min / spec.tick - 0.001).ceil() as i32;
    let last = (spec.max / spec.tick + 0.001).floor() as i32;
    let major_every = spec.major_every.max(1);
    for i in first..=last {
        let at = i as f32 * spec.tick;
        let x = centre_x + (at - *value) * spec.pixels_per_unit;
        if x < strip.left() + 2.0 || x > strip.right() - 2.0 {
            continue;
        }
        let fade_lin = (1.0 - (x - centre_x).abs() / half_w).clamp(0.0, 1.0);
        let fade = fade_lin * fade_lin * (3.0 - 2.0 * fade_lin);
        let major = i.rem_euclid(major_every) == 0;
        let rest_tick = (at - spec.rest).abs() < spec.tick * 0.5;
        let frac = if rest_tick { 0.62 } else if major { 0.46 } else { 0.24 };
        let alpha = (if rest_tick { 0.85 } else if major { 0.60 } else { 0.30 }) * fade;
        let half_len = strip.height() * frac * 0.5;
        clip.line_segment(
            [pos2(x, strip.center().y - half_len), pos2(x, strip.center().y + half_len)],
            Stroke::new(1.5, theme::white(alpha)),
        );
    }

    // Fixed green center needle (extends when active)
    let inset = 3.0 - 2.0 * active;
    let needle = Rect::from_min_max(
        pos2(centre_x - 1.0, strip.top() + inset),
        pos2(centre_x + 1.0, strip.bottom() - inset),
    );
    p.rect_filled(needle, theme::radius(1.0), theme::accent());

    // Right-aligned readout
    widgets::text_truncated(
        &p,
        pos2(rect.right(), rect.center().y),
        Align2::RIGHT_CENTER,
        &Txt::new(format(*value), 11.5).color(theme::fg()),
        spec.value_w - 4.0,
    );

    (changed, dragging)
}

// ---- Full-width proportional segmented bar (matches Toolkit's SegmentedControl) -----------------

pub(super) struct BarOption<'a, T> {
    pub value: T,
    pub label: &'a str,
    pub hint: Option<&'a str>,
    pub dot: bool,
}

/// Full-width recessed segmented bar (`height: 32px`, `radius: 10px`) with a smoothly sliding highlight pill.
/// Unlike `widgets::segmented`, this fills the full `width` proportionally so long labels in French/Japanese
/// never clip and supports `selected: Option<T>` (hiding the pill when `None`, e.g. manual framing).
pub(super) fn draw_segmented_bar<T: Copy + PartialEq>(
    ui: &mut Ui,
    id_salt: impl egui::AsIdSalt,
    rect: Rect,
    selected: &mut Option<T>,
    options: &[BarOption<'_, T>],
) -> bool {
    if options.is_empty() {
        return false;
    }
    let id = ui.scope_id().with(id_salt);
    let pad = 3.0;
    let inner_w = (rect.width() - pad * 2.0).max(1.0);
    let item_h = (rect.height() - pad * 2.0).max(18.0);

    // Measure natural label widths so space is distributed proportionally (keeping French/Japanese readable).
    let font_size = if options.len() >= 6 { 11.5 } else { 12.0 };
    let natural = |size: f32| -> Vec<f32> {
        let wide = |o: &BarOption<'_, T>| widgets::text_size(ui, &Txt::new(retro::caps(o.label), size).weight(weight::MEDIUM)).x;
        options.iter().map(|o| wide(o) + if o.dot { 8.0 } else { 0.0 } + 14.0).collect()
    };
    let mut naturals = natural(font_size);
    let beside: f32 = options.iter().map(|o| if o.dot { 22.0 } else { 14.0 }).sum();
    let fitted = retro::fit(font_size, naturals.iter().sum::<f32>() - beside, inner_w - beside);
    if fitted != font_size {
        naturals = natural(fitted);
    }
    let font_size = fitted;
    let widths = distribute_widths(&naturals, inner_w);

    let p = ui.painter().clone();
    p.rect_filled(rect, theme::radius(10.0), theme::ink_950());
    p.rect_stroke(rect, theme::radius(10.0), Stroke::new(1.0, if retro::on() { retro::dim() } else { theme::white(0.04) }), StrokeKind::Inside);

    let mut rects = Vec::with_capacity(options.len());
    let mut x = rect.left() + pad;
    for w in &widths {
        rects.push(Rect::from_min_size(pos2(x, rect.top() + pad), vec2(*w, item_h)));
        x += *w;
    }

    let mut changed = false;
    let mut responses = Vec::with_capacity(options.len());
    for (i, o) in options.iter().enumerate() {
        let mut resp = ui.interact(rects[i], id.with(i), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        if let Some(h) = o.hint {
            resp = resp.on_hover_text(h);
        }
        if widgets::pressed(&resp) && *selected != Some(o.value) {
            *selected = Some(o.value);
            changed = true;
        }
        responses.push(resp);
    }

    // Sliding highlight pill (hidden when selected is None).
    if let Some(active_idx) = selected.and_then(|v| options.iter().position(|o| o.value == v)) {
        let r = rects[active_idx];
        let [l, w] = anim::spring(ui.ctx(), id.with("pill"), [r.left() - rect.left(), r.width()], Spring::BOUNCY);
        let w = w.clamp(0.0, inner_w);
        let l = l.clamp(pad, (rect.width() - pad - w).max(pad));
        let pill = Rect::from_min_size(pos2(rect.left() + l, r.top()), vec2(w, r.height()));
        p.rect_filled(pill, theme::radius(8.0), retro::chosen(theme::ink_600(), 1.0));
    }

    for (i, o) in options.iter().enumerate() {
        let active = *selected == Some(o.value);
        let hovered = responses[i].hovered();
        let target = if active {
            Color32::WHITE
        } else if hovered {
            theme::fg()
        } else {
            theme::fg_3()
        };
        let color = anim::color(ui.ctx(), id.with(("c", i)), target, Spring::SNAPPY);
        let txt = Txt::new(retro::caps(o.label), font_size)
            .weight(if active { weight::SEMIBOLD } else { weight::MEDIUM })
            .color(color);
        let lw = widgets::text_size(ui, &txt).x;
        let dot_extra = if o.dot { 8.0 } else { 0.0 };
        let max_label_w = (rects[i].width() - 8.0 - dot_extra).max(10.0);
        let drawn_w = lw.min(max_label_w);
        let total = drawn_w + dot_extra;
        let x0 = rects[i].center().x - total * 0.5;
        widgets::text_truncated(&p, pos2(x0, rects[i].center().y), Align2::LEFT_CENTER, &txt, max_label_w);
        if o.dot {
            p.circle_filled(pos2(x0 + drawn_w + 5.0, rects[i].center().y), 2.5, theme::accent());
        }
    }

    changed
}

/// Distributes `total_w` across items so every item gets its natural width plus equal spare room,
/// or shrinks proportionally if the total natural width exceeds `total_w`.
pub(super) fn distribute_widths(naturals: &[f32], total_w: f32) -> Vec<f32> {
    if naturals.is_empty() {
        return Vec::new();
    }
    let sum: f32 = naturals.iter().sum();
    if sum <= 0.001 {
        return vec![total_w / naturals.len() as f32; naturals.len()];
    }
    if sum <= total_w {
        let extra = (total_w - sum) / naturals.len() as f32;
        naturals.iter().map(|w| w + extra).collect()
    } else {
        let k = total_w / sum;
        naturals.iter().map(|w| w * k).collect()
    }
}

// ---- Compact ToggleSwitch & PhotoshootSlider (for Effects & compact rows) -----------------------

/// Compact pill switch (`34×19px`) matching Toolkit's `ToggleSwitch` for dense rows like Effects.
pub(super) fn draw_compact_toggle(
    ui: &mut Ui,
    id_salt: impl egui::AsIdSalt,
    rect: Rect,
    on: &mut bool,
    enabled: bool,
) -> bool {
    let id = ui.scope_id().with(id_salt);
    let sw = Rect::from_center_size(rect.center(), vec2(34.0, 19.0));
    let resp = ui.interact(sw, id, if enabled { Sense::click() } else { Sense::hover() });
    let mut changed = false;
    if enabled && widgets::pressed(&resp) {
        *on = !*on;
        changed = true;
    }
    let k = anim::toggle(ui.ctx(), id.with("k"), *on, Spring::BOUNCY);
    let fill = anim::toggle(ui.ctx(), id.with("f"), *on, Spring::SOFT).clamp(0.0, 1.0);
    let mut p = ui.painter().clone();
    if !enabled {
        p.multiply_opacity(0.35);
    }
    if orbiters_ui::retro::on() {
        orbiters_ui::retro::switch(&p, sw, k.clamp(0.0, 1.0), fill, resp.hovered());
    } else {
        p.rect_filled(sw, theme::radius(sw.height() * 0.5), theme::mix(theme::ink_600(), theme::accent(), fill));
        let knob_r = 7.0;
        let cx = sw.left() + 2.5 + knob_r + k * (sw.width() - 5.0 - knob_r * 2.0);
        p.circle_filled(pos2(cx, sw.center().y), knob_r, Color32::WHITE);
    }
    if enabled {
        let _ = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    changed
}

/// Inline slider matching `PhotoshootSlider.cs`: 4px rounded track, green fill from zero (supporting signed ranges
/// like Vignette `-100%..+100%` with a subtle center zero dot), and crisp 6px knob.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_effect_slider(
    ui: &mut Ui,
    id_salt: impl egui::AsIdSalt,
    track: Rect,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    whole: bool,
    enabled: bool,
    tooltip: Option<&str>,
) -> (bool, bool) {
    let id = ui.scope_id().with(id_salt);
    let (min, max) = (*range.start(), *range.end());
    let knob_r = 6.0;
    let left = track.left() + knob_r;
    let right = (track.right() - knob_r).max(left + 4.0);

    let mut resp = ui.interact(track, id, if enabled { Sense::click_and_drag() } else { Sense::hover() });
    if let Some(tip) = tooltip {
        resp = resp.on_hover_text(tip);
    }
    if enabled {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }

    let mut changed = false;
    let dragging = enabled && (resp.dragged() || resp.is_pointer_button_down_on());
    if enabled {
        if let (true, Some(ptr)) = (dragging, resp.interact_pointer_pos()) {
            let t = ((ptr.x - left) / (right - left)).clamp(0.0, 1.0);
            let mut next = (min + t * (max - min)).clamp(min, max);
            if whole {
                next = next.round();
            }
            if (next - *value).abs() > 1e-4 {
                *value = next;
                changed = true;
            }
        }
        if resp.drag_stopped() {
            changed = true;
        }
    }

    let frac = |v: f32| if max > min { ((v - min) / (max - min)).clamp(0.0, 1.0) } else { 0.0 };
    let y = track.center().y;
    let x = left + (right - left) * frac(*value);
    let signed = min < 0.0 && max > 0.0;
    let origin_x = left + (right - left) * frac(if signed { 0.0 } else { min });

    let mut p = ui.painter().clone();
    if !enabled {
        p.multiply_opacity(0.32);
    }
    p.line_segment([pos2(left, y), pos2(right, y)], Stroke::new(4.0, theme::ink_700()));
    if (x - origin_x).abs() > 0.5 {
        p.line_segment([pos2(origin_x, y), pos2(x, y)], Stroke::new(4.0, theme::accent()));
    }
    if signed {
        p.circle_filled(pos2(origin_x, y), 1.8, theme::white(0.40));
    }
    let hover = anim::toggle(ui.ctx(), id.with("h"), enabled && (resp.hovered() || dragging), Spring::SNAPPY);
    p.circle_filled(pos2(x, y), knob_r + 0.8 * hover, Color32::from_rgb(242, 242, 242));

    (changed, dragging)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orbit_view_matches_unity_facing_and_head_vectors() {
        // At 0° yaw, 0° tilt: forward faces straight at viewer (0, 0, +1); up is at top of ball (0, -1, 0).
        let fwd0 = orbit_view([0.0, 0.0, 1.0], 0.0, 0.0);
        assert!(fwd0[0].abs() < 1e-5 && fwd0[1].abs() < 1e-5 && (fwd0[2] - 1.0).abs() < 1e-5);
        let top0 = orbit_view([0.0, 1.0, 0.0], 0.0, 0.0);
        assert!(top0[0].abs() < 1e-5 && (top0[1] + 1.0).abs() < 1e-5 && top0[2].abs() < 1e-5);

        // Positive yaw moves forward dot left (-x); positive tilt moves forward dot down (+y) and brings top forward (+z).
        let fwd_y = orbit_view([0.0, 0.0, 1.0], 45.0_f32.to_radians(), 0.0);
        assert!(fwd_y[0] < -0.5 && fwd_y[2] > 0.5);
        let fwd_t = orbit_view([0.0, 0.0, 1.0], 0.0, 30.0_f32.to_radians());
        assert!(fwd_t[1] > 0.4 && fwd_t[2] > 0.8);
        let top_t = orbit_view([0.0, 1.0, 0.0], 0.0, 30.0_f32.to_radians());
        assert!(top_t[2] > 0.4);
    }

    #[test]
    fn orbit_readout_matches_my_avatar() {
        assert_eq!(format_orbit_readout(0.0, 0.0), "0°");
        assert_eq!(format_orbit_readout(65.0, 0.2), "65°");
        assert_eq!(format_orbit_readout(65.0, 11.0), "65° · tilt 11°");
        assert_eq!(format_orbit_readout(-30.0, -8.0), "-30° · tilt -8°");
    }

    #[test]
    fn segmented_widths_always_fit_available_width() {
        let w = distribute_widths(&[40.0, 55.0, 90.0, 80.0, 50.0, 45.0], 440.0);
        assert!((w.iter().sum::<f32>() - 440.0).abs() < 0.01);
        assert!(w[2] > w[0], "longer French label gets proportionally more room");

        let tight = distribute_widths(&[40.0, 55.0, 90.0, 80.0, 50.0, 45.0], 300.0);
        assert!((tight.iter().sum::<f32>() - 300.0).abs() < 0.01);
    }
}
