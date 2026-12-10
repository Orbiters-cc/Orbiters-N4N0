//! Right-column Style pane for the Photoshoot modal: Pose, Light, Background, Expression, Effects, and Text.
//! Drawn inside a single scroll area with Orbiters' own cards, swatches, toggles, sliders, and inline color picker.

use super::canvas::compact_slider;
use orbiters_i18n::{mark, tr};
use orbiters_projects::photoshoot::{
    CatalogPayload, StateDto, MAX_AMBIENT, MAX_TEXT_SIZE, MIN_TEXT_SIZE,
};
use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, Id, Mesh, Rect, Sense, Shape, Stroke, StrokeKind, TextureHandle, Ui,
    UiBuilder,
};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, SegOption, Size, Variant};
use orbiters_ui::{feedback, icons, paint};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum StyleTab {
    #[default]
    Pose,
    Light,
    Background,
    Expression,
    Effects,
    Text,
}

#[derive(Default)]
pub(super) struct StyleUiState {
    pub tab: StyleTab,
    pub expression_query: String,
    pub hex_bg: String,
    pub hex_text: String,
    pub text_picker_open: bool,
}

#[derive(Default)]
pub(super) struct StyleActions {
    /// `(interactive, refit, force_blendshapes)` when the studio state changed and needs a render.
    pub render: Option<(bool, bool, bool)>,
    pub add_pose: bool,
    pub remove_pose: Option<String>,
    pub add_background: bool,
    pub remove_background: Option<String>,
}

const DEFAULT_BG_SWATCHES: [[f32; 3]; 8] = [
    [0.19, 0.19, 0.21], // Studio charcoal
    [0.10, 0.11, 0.14], // Deep midnight
    [0.09, 0.24, 0.22], // Orbiters pine
    [0.17, 0.21, 0.36], // Cobalt dusk
    [0.32, 0.15, 0.27], // Plum studio
    [0.36, 0.22, 0.14], // Warm amber
    [0.86, 0.88, 0.91], // Soft paper
    [0.98, 0.98, 0.99], // Pure light
];

const DEFAULT_TEXT_SWATCHES: [[f32; 3]; 6] = [
    [1.00, 1.00, 1.00], // White
    [0.09, 0.09, 0.11], // Ink
    [0.99, 0.80, 0.28], // Gold
    [0.98, 0.42, 0.38], // Coral
    [0.36, 0.78, 0.98], // Sky
    [0.72, 0.52, 0.98], // Violet
];

const LIGHT_FALLBACK_TINTS: [Color32; 9] = [
    Color32::from_rgb(76, 82, 92),   // Studio
    Color32::from_rgb(98, 100, 108), // Soft
    Color32::from_rgb(112, 84, 62),  // Warm
    Color32::from_rgb(64, 86, 114),  // Cool
    Color32::from_rgb(60, 74, 90),   // Backlit
    Color32::from_rgb(56, 52, 64),   // Dramatic
    Color32::from_rgb(122, 72, 68),  // Sunset
    Color32::from_rgb(74, 52, 118),  // Neon
    Color32::from_rgb(38, 46, 70),   // Night
];

#[allow(clippy::too_many_arguments)]
pub(super) fn show(
    ui: &mut Ui,
    catalog: &CatalogPayload,
    state: &mut StateDto,
    style: &mut StyleUiState,
    swatches: &HashMap<String, TextureHandle>,
    shot_colors: &[[f32; 3]],
    disabled: bool,
) -> StyleActions {
    let mut act = StyleActions::default();
    let w = ui.available_width().max(240.0);

    if state.ref_sheet_open {
        // In Ref sheet mode, My Avatar keeps background color + pose + light + expression + effects (frame effects auto-off).
        draw_refsheet_color_card(ui, w, state, style, &mut act);
        ui.add_space(10.0);
    }

    draw_tab_grid(ui, w, state, style);
    ui.add_space(10.0);

    if disabled {
        let g = ui.painter().layout_job(
            Txt::new(tr("You are using a picked image file. Return to the live camera to adjust studio settings."), 12.0)
                .color(theme::fg_3())
                .line_height(18.0)
                .job(w - 24.0),
        );
        let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 20.0), Sense::hover());
        widgets::frame(ui.painter(), r, 14.0, theme::surface_soft());
        ui.painter().galley(r.min + vec2(12.0, 10.0), g, theme::fg_3());
        return act;
    }

    match style.tab {
        StyleTab::Pose => draw_pose_tab(ui, w, catalog, state, swatches, &mut act),
        StyleTab::Light => draw_light_tab(ui, w, catalog, state, swatches, &mut act),
        StyleTab::Background => draw_background_tab(ui, w, catalog, state, style, swatches, &mut act),
        StyleTab::Expression => draw_expression_tab(ui, w, catalog, state, style, &mut act),
        StyleTab::Effects => draw_effects_tab(ui, w, state, &mut act),
        StyleTab::Text => draw_text_tab(ui, w, catalog, state, style, shot_colors, &mut act),
    }

    act
}

fn draw_tab_grid(ui: &mut Ui, w: f32, state: &StateDto, style: &mut StyleUiState) {
    let expr_n = state.selected_face_blendshapes.len();
    let fx_n = state.effects.active_count();
    let text_on = !state.text.value.trim().is_empty();

    let tabs = [
        (StyleTab::Pose, icons::PERSON_ARMS_SPREAD, tr("Pose"), None),
        (StyleTab::Light, icons::SUN, tr("Light"), None),
        (StyleTab::Background, icons::IMAGE, tr("Background"), None),
        (StyleTab::Expression, icons::SMILEY, tr("Expression"), (expr_n > 0).then(|| expr_n.to_string())),
        (StyleTab::Effects, icons::SPARKLE, tr("Effects"), (fx_n > 0).then(|| fx_n.to_string())),
        (StyleTab::Text, icons::TEXT_T, tr("Text"), text_on.then(|| "1".to_string())),
    ];

    let cols = 3usize;
    let gap = 6.0;
    let cell_w = ((w - gap * (cols as f32 - 1.0)) / cols as f32).floor().max(80.0);
    let cell_h = 34.0;
    let rows = 2usize;
    let total_h = rows as f32 * cell_h + gap;
    let (grid, _) = ui.allocate_exact_size(vec2(w, total_h), Sense::hover());

    for (i, (tab, glyph, label, badge)) in tabs.iter().enumerate() {
        let col = i % cols;
        let row = i / cols;
        let r = Rect::from_min_size(
            pos2(grid.left() + col as f32 * (cell_w + gap), grid.top() + row as f32 * (cell_h + gap)),
            vec2(cell_w, cell_h),
        );
        let active = style.tab == *tab;
        let id = Id::unique(("ps-tab", i));
        let resp = ui.interact(r, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        if widgets::pressed(&resp) {
            style.tab = *tab;
        }
        let hover = anim::toggle(ui.ctx(), id.with("h"), resp.hovered(), Spring::SNAPPY);
        let fill = if active {
            theme::ink_600()
        } else {
            theme::mix(theme::surface_soft(), theme::ink_700(), hover)
        };
        let p = ui.painter();
        p.rect_filled(r, theme::radius(10.0), fill);
        if active {
            p.rect_stroke(r, theme::radius(10.0), Stroke::new(1.2, theme::alpha(theme::accent(), 0.7)), StrokeKind::Inside);
        }
        let fg = if active { Color32::WHITE } else { theme::mix(theme::fg_2(), theme::fg(), hover) };
        let icon_color = if active { theme::accent() } else { fg };
        widgets::icon(p, pos2(r.left() + 15.0, r.center().y), glyph, 14.0, icon_color);
        let badge_w = if badge.is_some() { 22.0 } else { 0.0 };
        widgets::text_truncated(
            p,
            pos2(r.left() + 28.0, r.center().y),
            Align2::LEFT_CENTER,
            &Txt::new(*label, 12.0).weight(if active { weight::SEMIBOLD } else { weight::MEDIUM }).color(fg),
            (r.width() - 36.0 - badge_w).max(20.0),
        );
        if let Some(b) = badge {
            let br = Rect::from_center_size(pos2(r.right() - 14.0, r.center().y), vec2(18.0, 16.0));
            p.rect_filled(br, theme::radius(8.0), theme::alpha(theme::accent(), 0.22));
            widgets::text(p, br.center(), Align2::CENTER_CENTER, &Txt::new(b, 10.0).weight(weight::SEMIBOLD).color(theme::accent()));
        }
    }
}

// ---- Pose ---------------------------------------------------------------------------------------

fn draw_pose_tab(
    ui: &mut Ui,
    w: f32,
    catalog: &CatalogPayload,
    state: &mut StateDto,
    swatches: &HashMap<String, TextureHandle>,
    act: &mut StyleActions,
) {
    if !catalog.has_animator {
        let msg = tr("This avatar has no Animator, so body poses cannot be applied.");
        let g = ui.painter().layout_job(Txt::new(msg, 12.0).color(theme::WARN).line_height(17.0).job(w - 24.0));
        let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 18.0), Sense::hover());
        widgets::frame(ui.painter(), r, 12.0, theme::alpha(theme::WARN, 0.1));
        ui.painter().galley(r.min + vec2(12.0, 9.0), g, theme::WARN);
        ui.add_space(8.0);
    }

    let total_tiles = catalog.poses.len() + 1; // +1 for Add pose tile
    let cols = 3usize;
    let gap = 8.0;
    let tile_w = ((w - gap * (cols as f32 - 1.0)) / cols as f32).floor().max(84.0);
    let tile_h = (tile_w * 0.78).round().max(76.0);
    let rows = total_tiles.div_ceil(cols);
    let (grid, _) = ui.allocate_exact_size(vec2(w, rows as f32 * tile_h + (rows.saturating_sub(1) as f32) * gap), Sense::hover());

    for (i, pose) in catalog.poses.iter().enumerate() {
        let r = tile_rect(grid, i, cols, tile_w, tile_h, gap);
        let selected = state.body_pose_index == i;
        let tex = swatches.get(&format!("pose:{i}"));
        let (clicked, removed) = draw_swatch_tile(
            ui,
            ("ps-pose", i),
            r,
            &pose.display_name,
            tex,
            None,
            selected,
            pose.custom,
            !catalog.has_animator && i > 0,
        );
        if removed {
            act.remove_pose = Some(pose.asset_path.clone());
        } else if clicked && state.body_pose_index != i {
            state.body_pose_index = i;
            act.render = Some((false, true, false));
        }
    }

    // "+ Add pose" tile
    let add_r = tile_rect(grid, catalog.poses.len(), cols, tile_w, tile_h, gap);
    if draw_add_tile(ui, "ps-add-pose", add_r, tr("Add pose")) {
        act.add_pose = true;
    }
}

// ---- Light --------------------------------------------------------------------------------------

fn draw_light_tab(
    ui: &mut Ui,
    w: f32,
    catalog: &CatalogPayload,
    state: &mut StateDto,
    swatches: &HashMap<String, TextureHandle>,
    act: &mut StyleActions,
) {
    let cols = 3usize;
    let gap = 8.0;
    let tile_w = ((w - gap * (cols as f32 - 1.0)) / cols as f32).floor().max(84.0);
    let tile_h = (tile_w * 0.78).round().max(76.0);
    let rows = catalog.lights.len().div_ceil(cols).max(1);
    let (grid, _) = ui.allocate_exact_size(vec2(w, rows as f32 * tile_h + (rows.saturating_sub(1) as f32) * gap), Sense::hover());

    for (i, light) in catalog.lights.iter().enumerate() {
        let r = tile_rect(grid, i, cols, tile_w, tile_h, gap);
        let selected = state.light_preset_index == i;
        let tex = swatches.get(&format!("light:{i}"));
        let fallback = LIGHT_FALLBACK_TINTS[i % LIGHT_FALLBACK_TINTS.len()];
        let (clicked, _) = draw_swatch_tile(ui, ("ps-light", i), r, &light.display_name, tex, Some(fallback), selected, false, false);
        if clicked && state.light_preset_index != i {
            state.light_preset_index = i;
            act.render = Some((false, false, false));
        }
    }

    ui.add_space(12.0);
    // Environment light (ambient intensity 0..300%)
    let (card, _) = ui.allocate_exact_size(vec2(w, 54.0), Sense::hover());
    widgets::frame(ui.painter(), card, 14.0, theme::surface_soft());
    let sl_rect = card.shrink2(vec2(12.0, 12.0));
    let (changed, dragging) = compact_slider(ui, "ps-ambient", sl_rect, tr("Environment"), &mut state.ambient_intensity, 0.0..=MAX_AMBIENT, |v| {
        format!("{:.0}%", v * 100.0)
    });
    if changed {
        act.render = Some((dragging, false, false));
    }
}

// ---- Background ---------------------------------------------------------------------------------

fn draw_background_tab(
    ui: &mut Ui,
    w: f32,
    catalog: &CatalogPayload,
    state: &mut StateDto,
    style: &mut StyleUiState,
    swatches: &HashMap<String, TextureHandle>,
    act: &mut StyleActions,
) {
    let total_tiles = catalog.backgrounds.len() + 1;
    let cols = 3usize;
    let gap = 8.0;
    let tile_w = ((w - gap * (cols as f32 - 1.0)) / cols as f32).floor().max(84.0);
    let tile_h = (tile_w * 0.78).round().max(76.0);
    let rows = total_tiles.div_ceil(cols);
    let (grid, _) = ui.allocate_exact_size(vec2(w, rows as f32 * tile_h + (rows.saturating_sub(1) as f32) * gap), Sense::hover());

    for (i, bg) in catalog.backgrounds.iter().enumerate() {
        let r = tile_rect(grid, i, cols, tile_w, tile_h, gap);
        let selected = state.background_index == i;
        let tex = swatches.get(&format!("bg:{i}"));
        let fill = bg.solid_color.then(|| rgba_to_c32(state.background_color));
        let label = if bg.solid_color { tr("Color") } else { bg.display_name.as_str() };
        let (clicked, removed) = draw_swatch_tile(ui, ("ps-bg", i), r, label, tex, fill, selected, bg.custom, false);
        if removed {
            act.remove_background = Some(bg.asset_path.clone());
        } else if clicked && state.background_index != i {
            state.background_index = i;
            act.render = Some((false, false, false));
        }
    }

    let add_r = tile_rect(grid, catalog.backgrounds.len(), cols, tile_w, tile_h, gap);
    if draw_add_tile(ui, "ps-add-bg", add_r, tr("Add image")) {
        act.add_background = true;
    }

    // Inline solid color picker when the solid color slot is selected
    let solid_selected = catalog.backgrounds.get(state.background_index).is_none_or(|b| b.solid_color);
    if solid_selected {
        ui.add_space(12.0);
        let (changed, dragging) = draw_color_picker_card(
            ui,
            w,
            "ps-bg-color",
            tr("Background color"),
            &mut state.background_color,
            &mut style.hex_bg,
            &DEFAULT_BG_SWATCHES,
            &[],
        );
        if changed {
            act.render = Some((dragging, false, false));
        }
    }
}

fn draw_refsheet_color_card(
    ui: &mut Ui,
    w: f32,
    state: &mut StateDto,
    style: &mut StyleUiState,
    act: &mut StyleActions,
) {
    let (changed, dragging) = draw_color_picker_card(
        ui,
        w,
        "ps-ref-bg-color",
        tr("Ref sheet backdrop"),
        &mut state.ref_sheet_background,
        &mut style.hex_bg,
        &DEFAULT_BG_SWATCHES,
        &[],
    );
    if changed {
        act.render = Some((dragging, false, false));
    }
}

// ---- Expression ---------------------------------------------------------------------------------

fn draw_expression_tab(
    ui: &mut Ui,
    w: f32,
    catalog: &CatalogPayload,
    state: &mut StateDto,
    style: &mut StyleUiState,
    act: &mut StyleActions,
) {
    if catalog.blendshapes.is_empty() {
        let msg = tr("No face blendshapes were found on this avatar.");
        let g = ui.painter().layout_job(Txt::new(msg, 12.5).color(theme::fg_3()).line_height(18.0).job(w - 24.0));
        let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 24.0), Sense::hover());
        widgets::frame(ui.painter(), r, 14.0, theme::surface_soft());
        ui.painter().galley(r.min + vec2(12.0, 12.0), g, theme::fg_3());
        return;
    }

    // Header row: status count + Clear button
    let (hdr, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
    let n = state.selected_face_blendshapes.len();
    let summary = if n == 0 {
        tr("Neutral face").to_string()
    } else {
        orbiters_i18n::tr_n("{count} expression active", "{count} expressions active", n as u64)
    };
    widgets::text(ui.painter(), pos2(hdr.left(), hdr.center().y), Align2::LEFT_CENTER, &Txt::new(summary, 12.5).color(theme::fg_2()));
    if n > 0 {
        let clear = Button::new(tr("Clear")).variant(Variant::Ghost).size(Size::Sm).id_salt("ps-expr-clear");
        let cw = clear.desired_width(ui);
        if widgets::activated(&clear.show_at(ui, Rect::from_min_size(pos2(hdr.right() - cw, hdr.top()), vec2(cw, 30.0)))) {
            state.selected_face_blendshapes.clear();
            act.render = Some((false, true, true));
        }
    }

    if catalog.blendshapes.len() > 12 {
        ui.add_space(6.0);
        widgets::search_field_clearable(ui, "ps-expr-search", &mut style.expression_query, tr("Filter expressions…"), w);
    }

    ui.add_space(8.0);
    let q = style.expression_query.trim().to_lowercase();
    let filtered: Vec<&str> = catalog
        .blendshapes
        .iter()
        .map(|b| b.name.as_str())
        .filter(|name| q.is_empty() || name.to_lowercase().contains(&q))
        .collect();

    if filtered.is_empty() {
        widgets::text(
            ui.painter(),
            ui.cursor().min + vec2(0.0, 10.0),
            Align2::LEFT_CENTER,
            &Txt::new(tr("No matching expressions."), 12.0).color(theme::fg_3()),
        );
        ui.add_space(22.0);
        return;
    }

    // Wrapped flow of toggleable expression chips
    let mut row_x = 0.0_f32;
    let gap = 6.0;
    let chip_h = 28.0;
    let mut rows: Vec<Vec<(&str, f32)>> = vec![vec![]];
    for name in filtered {
        let tw = widgets::text_size(ui, &Txt::new(name, 12.0).weight(weight::MEDIUM)).x + 22.0;
        let cw = tw.min(w);
        if row_x > 0.0 && row_x + cw > w {
            rows.push(vec![]);
            row_x = 0.0;
        }
        rows.last_mut().unwrap().push((name, cw));
        row_x += cw + gap;
    }

    let total_h = rows.len() as f32 * chip_h + (rows.len().saturating_sub(1) as f32) * gap;
    let (area, _) = ui.allocate_exact_size(vec2(w, total_h), Sense::hover());

    for (ri, row) in rows.iter().enumerate() {
        let mut x = area.left();
        let y = area.top() + ri as f32 * (chip_h + gap);
        for (name, cw) in row {
            let r = Rect::from_min_size(pos2(x, y), vec2(*cw, chip_h));
            let active = state.selected_face_blendshapes.iter().any(|s| s.eq_ignore_ascii_case(name));
            let id = Id::unique(("ps-expr", *name));
            let resp = ui.interact(r, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let hover = anim::toggle(ui.ctx(), id.with("h"), resp.hovered(), Spring::SNAPPY);
            let fill = if active {
                theme::alpha(theme::accent(), 0.22 + 0.06 * hover)
            } else {
                theme::mix(theme::surface_soft(), theme::ink_700(), hover)
            };
            ui.painter().rect_filled(r, theme::radius(14.0), fill);
            if active {
                ui.painter().rect_stroke(r, theme::radius(14.0), Stroke::new(1.2, theme::accent()), StrokeKind::Inside);
            }
            let fg = if active { theme::accent() } else { theme::fg_2() };
            widgets::text_truncated(
                ui.painter(),
                pos2(r.left() + 11.0, r.center().y),
                Align2::LEFT_CENTER,
                &Txt::new(*name, 12.0).weight(if active { weight::SEMIBOLD } else { weight::MEDIUM }).color(fg),
                cw - 22.0,
            );
            if widgets::pressed(&resp) {
                if active {
                    state.selected_face_blendshapes.retain(|s| !s.eq_ignore_ascii_case(name));
                } else {
                    state.selected_face_blendshapes.push((*name).to_string());
                }
                act.render = Some((false, true, true));
            }
            x += cw + gap;
        }
    }
}

// ---- Effects ------------------------------------------------------------------------------------

fn draw_effects_tab(ui: &mut Ui, w: f32, state: &mut StateDto, act: &mut StyleActions) {
    let fx = &mut state.effects;

    draw_effect_row(ui, w, "ps-fx-bloom", tr("Bloom"), &mut fx.bloom.on, &mut fx.bloom.amount, 0.0..=3.0, act);

    // Comic / Halftone is binary on/off with Tones (2..=12), Dots toggle, and Dot size (2..=14 px)
    let comic_h = if !fx.halftone.on {
        44.0
    } else if fx.comic_dots {
        138.0
    } else {
        106.0
    };
    let (card, _) = ui.allocate_exact_size(vec2(w, comic_h), Sense::hover());
    widgets::frame(ui.painter(), card, 14.0, theme::surface_soft());
    let inner = card.shrink2(vec2(12.0, 8.0));
    widgets::text(ui.painter(), pos2(inner.left(), inner.top() + 14.0), Align2::LEFT_CENTER, &Txt::new(tr("Comic"), 13.0).weight(weight::MEDIUM));
    let sw_r = Rect::from_min_size(pos2(inner.right() - 48.0, inner.top()), vec2(48.0, 28.0));
    let mut su = ui.new_child(UiBuilder::new().max_rect(sw_r).id_salt("ps-fx-comic-u"));
    if widgets::toggle(&mut su, "ps-fx-comic-on", &mut fx.halftone.on) {
        act.render = Some((false, false, false));
    }
    if fx.halftone.on {
        let r1 = Rect::from_min_size(pos2(inner.left(), inner.top() + 34.0), vec2(inner.width(), 26.0));
        let mut tones = fx.comic_colors.clamp(2, 12) as f32;
        let (c1, d1) = compact_slider(ui, "ps-fx-comic-tones", r1, tr("Tones"), &mut tones, 2.0..=12.0, |v| format!("{:.0}", v.round()));
        if c1 {
            fx.comic_colors = tones.round().clamp(2.0, 12.0) as i32;
            act.render = Some((d1, false, false));
        }

        let r2 = Rect::from_min_size(pos2(inner.left(), inner.top() + 64.0), vec2(inner.width(), 28.0));
        widgets::text(ui.painter(), pos2(r2.left(), r2.center().y), Align2::LEFT_CENTER, &Txt::new(tr("Halftone dots"), 12.0).color(theme::fg_2()));
        let dsw = Rect::from_min_size(pos2(r2.right() - 48.0, r2.top()), vec2(48.0, 28.0));
        let mut dsu = ui.new_child(UiBuilder::new().max_rect(dsw).id_salt("ps-fx-dots-u"));
        if widgets::toggle(&mut dsu, "ps-fx-comic-dots", &mut fx.comic_dots) {
            act.render = Some((false, false, false));
        }

        if fx.comic_dots {
            let r3 = Rect::from_min_size(pos2(inner.left(), inner.top() + 96.0), vec2(inner.width(), 26.0));
            let mut size = fx.comic_dot_size.clamp(0.0, 1.0);
            let (c3, d3) = compact_slider(ui, "ps-fx-dot-px", r3, tr("Dot size"), &mut size, 0.0..=1.0, |v| format!("{:.0} px", comic_dot_px(v)));
            if c3 {
                fx.comic_dot_size = size;
                act.render = Some((d3, false, false));
            }
        }
    }
    ui.add_space(6.0);

    draw_effect_row(ui, w, "ps-fx-ao", tr("Ambient occlusion"), &mut fx.ambient_occlusion.on, &mut fx.ambient_occlusion.amount, 0.0..=3.0, act);
    draw_effect_row(ui, w, "ps-fx-dof", tr("Depth of field"), &mut fx.depth_of_field.on, &mut fx.depth_of_field.amount, 0.0..=3.0, act);
    draw_effect_row(ui, w, "ps-fx-ca", tr("Chromatic aberration"), &mut fx.chromatic_aberration.on, &mut fx.chromatic_aberration.amount, 0.0..=3.0, act);
    draw_effect_row(ui, w, "ps-fx-grain", tr("Film grain"), &mut fx.grain.on, &mut fx.grain.amount, 0.0..=1.0, act);
    draw_effect_row(ui, w, "ps-fx-lens", tr("Lens distortion"), &mut fx.lens_distortion.on, &mut fx.lens_distortion.amount, 0.0..=1.0, act);
    draw_effect_row(ui, w, "ps-fx-vignette", tr("Vignette"), &mut fx.vignette.on, &mut fx.vignette.amount, -1.0..=1.0, act);
}

#[allow(clippy::too_many_arguments)]
fn draw_effect_row(
    ui: &mut Ui,
    w: f32,
    salt: &'static str,
    label: &str,
    on: &mut bool,
    amount: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    act: &mut StyleActions,
) {
    let signed = *range.start() < 0.0;
    let h = if *on { 76.0 } else { 44.0 };
    let (card, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    widgets::frame(ui.painter(), card, 14.0, theme::surface_soft());
    let inner = card.shrink2(vec2(12.0, 8.0));
    widgets::text(ui.painter(), pos2(inner.left(), inner.top() + 14.0), Align2::LEFT_CENTER, &Txt::new(label, 13.0).weight(weight::MEDIUM));
    let sw = Rect::from_min_size(pos2(inner.right() - 48.0, inner.top()), vec2(48.0, 28.0));
    let mut su = ui.new_child(UiBuilder::new().max_rect(sw).id_salt((salt, "u")));
    if widgets::toggle(&mut su, (salt, "on"), on) {
        act.render = Some((false, false, false));
    }
    if *on {
        let sl = Rect::from_min_size(pos2(inner.left(), inner.top() + 34.0), vec2(inner.width(), 26.0));
        let (changed, dragging) = compact_slider(ui, (salt, "amt"), sl, tr("Strength"), amount, range, |v| {
            let pct = (v * 100.0).round();
            if signed && pct > 0.0 {
                format!("+{pct:.0}%")
            } else {
                format!("{pct:.0}%")
            }
        });
        if changed {
            act.render = Some((dragging, false, false));
        }
    }
    ui.add_space(6.0);
}

// ---- Text ---------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn draw_text_tab(
    ui: &mut Ui,
    w: f32,
    catalog: &CatalogPayload,
    state: &mut StateDto,
    style: &mut StyleUiState,
    shot_colors: &[[f32; 3]],
    act: &mut StyleActions,
) {
    if state.ref_sheet_open {
        let msg = tr("Text overlays apply to thumbnail shots. Switch to Thumbnail mode to add text.");
        let g = ui.painter().layout_job(Txt::new(msg, 12.0).color(theme::fg_3()).line_height(17.0).job(w - 24.0));
        let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 20.0), Sense::hover());
        widgets::frame(ui.painter(), r, 14.0, theme::surface_soft());
        ui.painter().galley(r.min + vec2(12.0, 10.0), g, theme::fg_3());
        return;
    }

    // Text input + clear button
    let clear_w = if state.text.value.is_empty() { 0.0 } else { 36.0 };
    let (row, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
    let field_r = Rect::from_min_size(row.min, vec2(w - clear_w, 36.0));
    let mut fu = ui.new_child(UiBuilder::new().max_rect(field_r).id_salt("ps-text-input-u"));
    let resp = widgets::text_field(&mut fu, "ps-text-input", &mut state.text.value, tr("Add text to the shot…"), field_r.width(), false);
    if resp.changed() {
        act.render = Some((false, false, false));
    }
    if !state.text.value.is_empty() {
        let cr = Rect::from_min_size(pos2(row.right() - 32.0, row.center().y - 16.0), vec2(32.0, 32.0));
        if widgets::activated(&IconButton::new(icons::X, mark("Clear text")).size(32.0, 14.0).id_salt("ps-text-clear").show_at(ui, cr)) {
            state.text.value.clear();
            act.render = Some((false, false, false));
        }
    }

    ui.add_space(10.0);

    // Look style 4-way segmented selector
    widgets::text(ui.painter(), ui.cursor().min + vec2(0.0, 8.0), Align2::LEFT_CENTER, &Txt::new(tr("Style"), 12.5).weight(weight::SEMIBOLD).color(theme::fg_2()));
    ui.add_space(20.0);
    let mut look_idx: usize = match state.text.style.as_str() {
        "Clean" => 0, // i18n: not shown (protocol enum)
        "Shadow" => 2, // i18n: not shown (protocol enum)
        "Glow" => 3, // i18n: not shown (protocol enum)
        _ => 1,
    };
    let look_opts = [
        SegOption::new(0, tr("Clean")),
        SegOption::new(1, tr("Outline")),
        SegOption::new(2, tr("Shadow")),
        SegOption::new(3, tr("Glow")),
    ];
    if widgets::segmented(ui, "ps-text-look", &mut look_idx, &look_opts, true) {
        state.text.style = match look_idx {
            0 => "Clean", // i18n: not shown (protocol enum)
            2 => "Shadow", // i18n: not shown (protocol enum)
            3 => "Glow", // i18n: not shown (protocol enum)
            _ => "Outline", // i18n: not shown (protocol enum)
        }
        .into();
        act.render = Some((false, false, false));
    }

    ui.add_space(10.0);

    // Size slider (3%..45%)
    let (size_r, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
    let (sc, sd) = compact_slider(ui, "ps-text-size", size_r, tr("Size"), &mut state.text.size, MIN_TEXT_SIZE..=MAX_TEXT_SIZE, |v| {
        format!("{:.0}%", v * 100.0)
    });
    if sc {
        act.render = Some((sd, false, false));
    }

    ui.add_space(10.0);

    // Color swatches (6 defaults + up to 3 vivid shot colors + custom toggle)
    let (chdr, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
    widgets::text(ui.painter(), pos2(chdr.left(), chdr.center().y), Align2::LEFT_CENTER, &Txt::new(tr("Color"), 12.5).weight(weight::SEMIBOLD).color(theme::fg_2()));
    let custom_lbl = if style.text_picker_open { tr("Hide picker") } else { tr("Custom color") };
    let cb = Button::new(custom_lbl).variant(Variant::Ghost).size(Size::Sm).id_salt("ps-text-custom-btn");
    let cw = cb.desired_width(ui);
    if widgets::activated(&cb.show_at(ui, Rect::from_min_size(pos2(chdr.right() - cw, chdr.center().y - 14.0), vec2(cw, 28.0)))) {
        style.text_picker_open = !style.text_picker_open;
    }

    ui.add_space(6.0);
    if draw_color_swatch_row(ui, w, "ps-text-sw", &mut state.text.color, &DEFAULT_TEXT_SWATCHES, shot_colors) {
        act.render = Some((false, false, false));
    }
    if style.text_picker_open {
        ui.add_space(8.0);
        let (cc, cd) = draw_color_picker_card(ui, w, "ps-text-picker", tr("Text color"), &mut state.text.color, &mut style.hex_text, &[], &[]);
        if cc {
            act.render = Some((cd, false, false));
        }
    }

    // Font picker (2-column cards)
    if !catalog.fonts.is_empty() {
        ui.add_space(12.0);
        widgets::text(ui.painter(), ui.cursor().min + vec2(0.0, 8.0), Align2::LEFT_CENTER, &Txt::new(tr("Font"), 12.5).weight(weight::SEMIBOLD).color(theme::fg_2()));
        ui.add_space(20.0);

        let cols = 2usize;
        let gap = 6.0;
        let cell_w = ((w - gap) / 2.0).floor().max(100.0);
        let cell_h = 34.0;
        let rows = catalog.fonts.len().div_ceil(cols);
        let (grid, _) = ui.allocate_exact_size(vec2(w, rows as f32 * cell_h + (rows.saturating_sub(1) as f32) * gap), Sense::hover());

        for (i, font) in catalog.fonts.iter().enumerate() {
            let col = i % cols;
            let row = i / cols;
            let r = Rect::from_min_size(
                pos2(grid.left() + col as f32 * (cell_w + gap), grid.top() + row as f32 * (cell_h + gap)),
                vec2(cell_w, cell_h),
            );
            let selected = state.text.font == font.asset_path || (state.text.font.is_empty() && i == 0);
            let id = Id::unique(("ps-font", i));
            let resp = ui.interact(r, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let hover = anim::toggle(ui.ctx(), id.with("h"), resp.hovered(), Spring::SNAPPY);
            let fill = if selected { theme::ink_600() } else { theme::mix(theme::surface_soft(), theme::ink_700(), hover) };
            ui.painter().rect_filled(r, theme::radius(10.0), fill);
            if selected {
                ui.painter().rect_stroke(r, theme::radius(10.0), Stroke::new(1.2, theme::accent()), StrokeKind::Inside);
            }
            widgets::text_truncated(
                ui.painter(),
                pos2(r.left() + 10.0, r.center().y),
                Align2::LEFT_CENTER,
                &Txt::new(&font.family_name, 12.0).weight(if selected { weight::SEMIBOLD } else { weight::MEDIUM }).color(if selected { Color32::WHITE } else { theme::fg_2() }),
                r.width() - 20.0,
            );
            if widgets::pressed(&resp) {
                state.text.font = font.asset_path.clone();
                act.render = Some((false, false, false));
            }
        }
    }

    ui.add_space(8.0);
    let hint = ui.painter().layout_job(
        Txt::new(tr("Drag the text on the preview to position it, or pull its corner handle to resize."), 11.0)
            .color(theme::fg_3())
            .line_height(16.0)
            .job(w),
    );
    let (hr, _) = ui.allocate_exact_size(vec2(w, hint.size().y + 4.0), Sense::hover());
    ui.painter().galley(hr.min, hint, theme::fg_3());
}

// ---- Reusable swatch tiles & inline HSV/Hex color picker ---------------------------------------

fn tile_rect(grid: Rect, i: usize, cols: usize, tile_w: f32, tile_h: f32, gap: f32) -> Rect {
    let col = i % cols;
    let row = i / cols;
    Rect::from_min_size(
        pos2(grid.left() + col as f32 * (tile_w + gap), grid.top() + row as f32 * (tile_h + gap)),
        vec2(tile_w, tile_h),
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_swatch_tile(
    ui: &mut Ui,
    salt: impl egui::AsIdSalt,
    rect: Rect,
    label: &str,
    tex: Option<&TextureHandle>,
    solid_fill: Option<Color32>,
    selected: bool,
    removable: bool,
    disabled: bool,
) -> (bool, bool) {
    let id = ui.scope_id().with(salt);
    let remove_r = Rect::from_center_size(pos2(rect.right() - 13.0, rect.top() + 13.0), vec2(20.0, 20.0));
    let mut removed = false;
    let resp = ui.interact(rect, id, if disabled { Sense::hover() } else { Sense::click() });
    let hover = anim::toggle(ui.ctx(), id.with("h"), !disabled && resp.hovered(), Spring::SNAPPY);
    let p = ui.painter().clone();

    widgets::frame(&p, rect, 12.0, theme::ink_850());

    let pic_r = rect.shrink(2.0);
    if let Some(t) = tex {
        paint::squircle_texture(
            &p,
            pic_r,
            [theme::squircle(10.0); 4],
            t.id(),
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            if disabled { Color32::WHITE.gamma_multiply(0.45) } else { Color32::WHITE },
        );
    } else if let Some(fill) = solid_fill {
        p.rect_filled(pic_r, theme::radius(10.0), fill);
    } else {
        feedback::shimmer(&p, pic_r, 10.0);
    }

    // Bottom caption scrim so swatch labels are always crisp and readable.
    let scrim = Rect::from_min_max(pos2(pic_r.left(), pic_r.bottom() - 24.0), pic_r.max);
    p.rect_filled(scrim, theme::radius(8.0), theme::black(0.62));
    widgets::text_truncated(
        &p,
        pos2(scrim.left() + 7.0, scrim.center().y),
        Align2::LEFT_CENTER,
        &Txt::new(label, 11.0).weight(if selected { weight::SEMIBOLD } else { weight::MEDIUM }).color(if disabled { theme::fg_3() } else { Color32::WHITE }),
        scrim.width() - 14.0,
    );

    if selected {
        p.rect_stroke(rect, theme::radius(12.0), Stroke::new(2.0, theme::accent()), StrokeKind::Inside);
    } else if hover > 0.02 {
        p.rect_stroke(rect, theme::radius(12.0), Stroke::new(1.2, theme::white(0.28 * hover)), StrokeKind::Inside);
    }

    if removable && (resp.hovered() || ui.rect_contains_pointer(remove_r)) {
        let rm_resp = ui.interact(remove_r, id.with("rm"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr("Remove"));
        p.circle_filled(remove_r.center(), 9.0, theme::black(0.75));
        widgets::icon(&p, remove_r.center(), icons::X, 10.0, Color32::WHITE);
        if widgets::activated(&rm_resp) {
            removed = true;
        }
    }

    let clicked = !disabled && !removed && widgets::activated(&resp.on_hover_cursor(if disabled { CursorIcon::Default } else { CursorIcon::PointingHand }));
    (clicked, removed)
}

fn draw_add_tile(ui: &mut Ui, salt: &'static str, rect: Rect, label: &str) -> bool {
    let id = ui.scope_id().with(salt);
    let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let hover = anim::toggle(ui.ctx(), id.with("h"), resp.hovered(), Spring::SNAPPY);
    let p = ui.painter();
    p.rect_filled(rect, theme::radius(12.0), theme::mix(theme::surface_soft(), theme::ink_700(), hover));
    p.rect_stroke(rect, theme::radius(12.0), Stroke::new(1.2, theme::white(0.14 + 0.16 * hover)), StrokeKind::Inside);
    widgets::icon(p, pos2(rect.center().x, rect.center().y - 9.0), icons::PLUS, 16.0, theme::mix(theme::fg_2(), theme::accent(), hover));
    widgets::text_truncated(
        p,
        pos2(rect.center().x, rect.center().y + 12.0),
        Align2::CENTER_CENTER,
        &Txt::new(label, 11.0).weight(weight::MEDIUM).color(theme::fg_2()),
        rect.width() - 12.0,
    );
    widgets::activated(&resp)
}

fn draw_color_swatch_row(
    ui: &mut Ui,
    w: f32,
    salt: &'static str,
    rgba: &mut [f32; 4],
    defaults: &[[f32; 3]],
    shot_colors: &[[f32; 3]],
) -> bool {
    let mut changed = false;
    let total = defaults.len() + shot_colors.len();
    if total == 0 {
        return false;
    }
    let (row, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
    let mut x = row.left();
    let d = 24.0;
    let gap = 7.0;

    let mut draw_one = |x: &mut f32, i: usize, rgb: [f32; 3], tip: Option<&str>| {
        if *x + d > row.right() + 1.0 {
            return;
        }
        let r = Rect::from_min_size(pos2(*x, row.center().y - d * 0.5), vec2(d, d));
        let mut resp = ui.interact(r, Id::unique((salt, i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        if let Some(t) = tip {
            resp = resp.on_hover_text(t);
        }
        let c = Color32::from_rgb((rgb[0] * 255.0).round() as u8, (rgb[1] * 255.0).round() as u8, (rgb[2] * 255.0).round() as u8);
        let active = (rgba[0] - rgb[0]).abs() < 0.03 && (rgba[1] - rgb[1]).abs() < 0.03 && (rgba[2] - rgb[2]).abs() < 0.03;
        ui.painter().circle_filled(r.center(), d * 0.5 - 1.5, c);
        ui.painter().circle_stroke(
            r.center(),
            d * 0.5 - 0.5,
            Stroke::new(if active { 2.0 } else { 1.0 }, if active { theme::accent() } else { theme::white(0.22) }),
        );
        if widgets::pressed(&resp) {
            *rgba = [rgb[0], rgb[1], rgb[2], 1.0];
            changed = true;
        }
        *x += d + gap;
    };

    for (i, rgb) in defaults.iter().enumerate() {
        draw_one(&mut x, i, *rgb, None);
    }
    if !shot_colors.is_empty() && !defaults.is_empty() {
        ui.painter().line_segment([pos2(x + 2.0, row.top() + 5.0), pos2(x + 2.0, row.bottom() - 5.0)], Stroke::new(1.0, theme::white(0.12)));
        x += 10.0;
    }
    for (j, rgb) in shot_colors.iter().enumerate() {
        draw_one(&mut x, defaults.len() + j, *rgb, Some(tr("Color sampled from the shot")));
    }
    changed
}

/// Inline Orbiters-styled HSV square + Hue slider + Hex input + optional swatch row.
#[allow(clippy::too_many_arguments)]
fn draw_color_picker_card(
    ui: &mut Ui,
    w: f32,
    salt: &'static str,
    title: &str,
    rgba: &mut [f32; 4],
    hex_buf: &mut String,
    presets: &[[f32; 3]],
    extra: &[[f32; 3]],
) -> (bool, bool) {
    let mut changed = false;
    let mut dragging = false;

    let has_presets = !presets.is_empty() || !extra.is_empty();
    let card_h = if has_presets { 196.0 } else { 160.0 };
    let (card, _) = ui.allocate_exact_size(vec2(w, card_h), Sense::hover());
    widgets::frame(ui.painter(), card, 14.0, theme::surface_soft());
    let inner = card.shrink2(vec2(12.0, 10.0));
    let mut cu = ui.new_child(UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)).id_salt((salt, "card")));

    // Header: Title + current color chip + Hex field
    let (hdr, _) = cu.allocate_exact_size(vec2(inner.width(), 32.0), Sense::hover());
    widgets::text(cu.painter(), pos2(hdr.left(), hdr.center().y), Align2::LEFT_CENTER, &Txt::new(title, 12.5).weight(weight::SEMIBOLD).color(theme::fg_2()));

    let hex_w = 94.0;
    let chip_r = Rect::from_min_size(pos2(hdr.right() - hex_w - 30.0, hdr.center().y - 11.0), vec2(22.0, 22.0));
    cu.painter().rect_filled(chip_r, theme::radius(6.0), rgba_to_c32(*rgba));
    cu.painter().rect_stroke(chip_r, theme::radius(6.0), Stroke::new(1.0, theme::white(0.22)), StrokeKind::Inside);

    let hex_id = cu.scope_id().with((salt, "hex"));
    let hex_focused = cu.memory(|m| m.has_focus(hex_id));
    if !hex_focused {
        *hex_buf = rgba_to_hex(*rgba);
    }
    let hex_r = Rect::from_min_size(pos2(hdr.right() - hex_w, hdr.center().y - 16.0), vec2(hex_w, 32.0));
    let mut hu = cu.new_child(UiBuilder::new().max_rect(hex_r).id_salt((salt, "hex-u")));
    let hex_resp = widgets::text_field(&mut hu, (salt, "hex-field"), hex_buf, "#303030", hex_w, true);
    if hex_resp.changed() {
        if let Some(parsed) = parse_hex(hex_buf) {
            *rgba = parsed;
            changed = true;
        }
    }

    cu.add_space(8.0);

    // 2D SV square + Hue rainbow bar
    let (mut h, mut s, mut v) = rgb_to_hsv(rgba[0], rgba[1], rgba[2]);
    let hue_mem_id = Id::unique((salt, "hue-mem"));
    if s < 1e-3 {
        h = cu.ctx().data(|d| d.get_temp::<f32>(hue_mem_id).unwrap_or(h));
    }

    let sv_h = 80.0;
    let (sv_rect, _) = cu.allocate_exact_size(vec2(inner.width(), sv_h), Sense::hover());
    paint_sv_square(cu.painter(), sv_rect, h);
    let sv_resp = cu.interact(sv_rect, Id::unique((salt, "sv")), Sense::click_and_drag()).on_hover_cursor(CursorIcon::Crosshair);
    if let (true, Some(ptr)) = (sv_resp.is_pointer_button_down_on() || sv_resp.dragged(), sv_resp.interact_pointer_pos()) {
        s = ((ptr.x - sv_rect.left()) / sv_rect.width()).clamp(0.0, 1.0);
        v = (1.0 - (ptr.y - sv_rect.top()) / sv_rect.height()).clamp(0.0, 1.0);
        let (r, g, b) = hsv_to_rgb(h, s, v);
        *rgba = [r, g, b, 1.0];
        *hex_buf = rgba_to_hex(*rgba);
        changed = true;
        dragging = true;
    }
    if sv_resp.drag_stopped() {
        changed = true;
        dragging = false;
    }
    let sv_knob = pos2(sv_rect.left() + s * sv_rect.width(), sv_rect.top() + (1.0 - v) * sv_rect.height());
    cu.painter().circle_stroke(sv_knob, 6.0, Stroke::new(2.0, Color32::WHITE));
    cu.painter().circle_stroke(sv_knob, 7.2, Stroke::new(1.0, theme::black(0.6)));

    cu.add_space(8.0);

    let (hue_rect, _) = cu.allocate_exact_size(vec2(inner.width(), 14.0), Sense::hover());
    paint_hue_bar(cu.painter(), hue_rect);
    let hue_resp = cu.interact(hue_rect, Id::unique((salt, "hue")), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
    if let (true, Some(ptr)) = (hue_resp.is_pointer_button_down_on() || hue_resp.dragged(), hue_resp.interact_pointer_pos()) {
        h = ((ptr.x - hue_rect.left()) / hue_rect.width()).clamp(0.0, 0.9999);
        cu.ctx().data_mut(|d| d.insert_temp(hue_mem_id, h));
        let (r, g, b) = hsv_to_rgb(h, s.max(0.01), v.max(0.01));
        *rgba = [r, g, b, 1.0];
        *hex_buf = rgba_to_hex(*rgba);
        changed = true;
        dragging = true;
    }
    if hue_resp.drag_stopped() {
        changed = true;
        dragging = false;
    }
    let hue_knob = pos2(hue_rect.left() + h * hue_rect.width(), hue_rect.center().y);
    cu.painter().circle_filled(hue_knob, 7.0, Color32::WHITE);
    cu.painter().circle_stroke(hue_knob, 7.0, Stroke::new(1.2, theme::black(0.45)));

    if has_presets {
        cu.add_space(8.0);
        if draw_color_swatch_row(&mut cu, inner.width(), salt, rgba, presets, extra) {
            *hex_buf = rgba_to_hex(*rgba);
            changed = true;
            dragging = false;
        }
    }

    (changed, dragging)
}

fn paint_sv_square(p: &egui::Painter, rect: Rect, hue: f32) {
    let (hr, hg, hb) = hsv_to_rgb(hue, 1.0, 1.0);
    let pure = Color32::from_rgb((hr * 255.0) as u8, (hg * 255.0) as u8, (hb * 255.0) as u8);
    let mut mesh = Mesh::default();
    let idx = |x: f32, y: f32, c: Color32, m: &mut Mesh| {
        let i = m.vertices.len() as u32;
        m.colored_vertex(pos2(x, y), c);
        i
    };
    // 2x1 horizontal white->pure hue, then vertical black gradient overlay
    let tl = idx(rect.left(), rect.top(), Color32::WHITE, &mut mesh);
    let tr = idx(rect.right(), rect.top(), pure, &mut mesh);
    let bl = idx(rect.left(), rect.bottom(), Color32::WHITE, &mut mesh);
    let br = idx(rect.right(), rect.bottom(), pure, &mut mesh);
    mesh.add_triangle(tl, tr, br);
    mesh.add_triangle(tl, br, bl);
    p.add(Shape::mesh(mesh));

    let mut shade = Mesh::default();
    let tl = idx(rect.left(), rect.top(), Color32::TRANSPARENT, &mut shade);
    let tr = idx(rect.right(), rect.top(), Color32::TRANSPARENT, &mut shade);
    let bl = idx(rect.left(), rect.bottom(), Color32::BLACK, &mut shade);
    let br = idx(rect.right(), rect.bottom(), Color32::BLACK, &mut shade);
    shade.add_triangle(tl, tr, br);
    shade.add_triangle(tl, br, bl);
    p.add(Shape::mesh(shade));

    p.rect_stroke(rect, theme::radius(6.0), Stroke::new(1.0, theme::white(0.14)), StrokeKind::Inside);
}

fn paint_hue_bar(p: &egui::Painter, rect: Rect) {
    const STOPS: [Color32; 7] = [
        Color32::from_rgb(255, 0, 0),
        Color32::from_rgb(255, 255, 0),
        Color32::from_rgb(0, 255, 0),
        Color32::from_rgb(0, 255, 255),
        Color32::from_rgb(0, 0, 255),
        Color32::from_rgb(255, 0, 255),
        Color32::from_rgb(255, 0, 0),
    ];
    let mut mesh = Mesh::default();
    let seg_w = rect.width() / 6.0;
    for i in 0..6 {
        let x0 = rect.left() + i as f32 * seg_w;
        let x1 = x0 + seg_w;
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(pos2(x0, rect.top()), STOPS[i]);
        mesh.colored_vertex(pos2(x1, rect.top()), STOPS[i + 1]);
        mesh.colored_vertex(pos2(x0, rect.bottom()), STOPS[i]);
        mesh.colored_vertex(pos2(x1, rect.bottom()), STOPS[i + 1]);
        mesh.add_triangle(base, base + 1, base + 3);
        mesh.add_triangle(base, base + 3, base + 2);
    }
    p.add(Shape::mesh(mesh));
    p.rect_stroke(rect, theme::radius(5.0), Stroke::new(1.0, theme::white(0.14)), StrokeKind::Inside);
}

fn rgba_to_c32(rgba: [f32; 4]) -> Color32 {
    Color32::from_rgb(
        (rgba[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgba[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgba[2].clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

fn rgba_to_hex(rgba: [f32; 4]) -> String {
    let c = rgba_to_c32(rgba);
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

fn parse_hex(s: &str) -> Option<[f32; 4]> {
    let t = s.trim().trim_start_matches('#');
    if t.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&t[0..2], 16).ok()? as f32 / 255.0;
    let g = u8::from_str_radix(&t[2..4], 16).ok()? as f32 / 255.0;
    let b = u8::from_str_radix(&t[4..6], 16).ok()? as f32 / 255.0;
    Some([r, g, b, 1.0])
}

fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d < 1e-6 {
        0.0
    } else if (max - r).abs() < 1e-6 {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if (max - g).abs() < 1e-6 {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    let s = if max < 1e-6 { 0.0 } else { d / max };
    (h, s, max)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    let i = (h * 6.0).floor() as i32;
    let f = h * 6.0 - i as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t = v * (1.0 - (1.0 - f) * s);
    match i.rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    }
}

/// The halftone dot cell in pixels of a 1080-pixel-high picture, as the Toolkit's photoshoot shows it
/// (`PhotoshootEffectSettings.ComicDotCell(1080)`: from 1/260 to 1/36 of the height).
fn comic_dot_px(size: f32) -> f32 {
    (1080.0 * (1.0 / 260.0 + (1.0 / 36.0 - 1.0 / 260.0) * size.clamp(0.0, 1.0))).round()
}

#[cfg(test)]
mod dot_tests {
    #[test]
    fn the_dot_size_reads_as_unity_shows_it() {
        // Unity: Mathf.RoundToInt(1080 * Mathf.Lerp(1/260, 1/36, size)).
        assert_eq!(super::comic_dot_px(0.0), 4.0);
        assert_eq!(super::comic_dot_px(0.3), 12.0);
        assert_eq!(super::comic_dot_px(1.0), 30.0);
    }
}
