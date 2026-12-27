//! Right-column Style card for the Photoshoot modal: Pose, Light, Background, Expression, Effects, and Text.
//! Mirrors My Avatar / Orbiters Toolkit's `PhotoshootPanel.Style.cs`, `PhotoshootPanel.Text.cs`, and `photoshoot.uss`
//! inside ONE single scroll area using Orbiters' own surfaces, radii, and controls.

use super::canvas::draw_card_link;
use super::orbit_sphere::{draw_compact_toggle, draw_effect_slider, draw_segmented_bar, BarOption};
use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, Id, Mesh, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, TextureHandle, Ui,
    UiBuilder,
};
use orbiters_i18n::{mark, tr, tr_ctx, tr_n};
use orbiters_projects::photoshoot::{
    CatalogPayload, LensDto, StateDto, SwatchKey, SwatchKind, DEFAULT_BG_COLOR, DEFAULT_REFSHEET_BG, FOCUS_DISTANCE,
    FOCUS_EYES, FOCUS_POINT, MAX_AMBIENT, MAX_FOCUS_DISTANCE, MAX_TEXT_SIZE, MIN_FOCUS_DISTANCE, MIN_TEXT_SIZE,
};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, SegOption, Size, Variant};
use orbiters_ui::{icons, paint, retro};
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

impl StyleTab {
    pub(super) fn swatch_kind(self) -> Option<SwatchKind> {
        match self {
            Self::Pose => Some(SwatchKind::Pose),
            Self::Light => Some(SwatchKind::Light),
            Self::Background => Some(SwatchKind::Background),
            Self::Expression | Self::Effects | Self::Text => None,
        }
    }
}

#[derive(Default)]
pub(super) struct StyleUiState {
    pub tab: StyleTab,
    /// The catalog's fonts loaded from the project, by asset path: each font card's own family.
    pub fonts: HashMap<String, egui::FontFamily>,
    pub expression_query: String,
    pub hex_bg: String,
    pub hex_text: String,
    /// The distance in focus in the picture shown, when the Toolkit says it.
    pub focus: Option<f32>,
}

#[derive(Default)]
pub(super) struct StyleActions {
    /// `(interactive, refit, force_blendshapes)` when the studio state changed and needs a render.
    pub render: Option<(bool, bool, bool)>,
    pub add_pose: bool,
    pub remove_pose: Option<String>,
    pub add_background: bool,
    pub remove_background: Option<String>,
    /// Active swatch tab + visible keys in view order so the background loader prioritizes them.
    pub visible_swatches: Option<(SwatchKind, Vec<SwatchKey>)>,
}

/// My Avatar's exact 9 curated background color swatches (`InlineColorPicker.Swatches`).
const CURATED_PICKER_SWATCHES: [[f32; 3]; 9] = [
    [0x30 as f32 / 255.0, 0x30 as f32 / 255.0, 0x30 as f32 / 255.0], // #303030
    [0x10 as f32 / 255.0, 0x12 as f32 / 255.0, 0x18 as f32 / 255.0], // #101218
    [0xF2 as f32 / 255.0, 0xF2 as f32 / 255.0, 0xF2 as f32 / 255.0], // #F2F2F2
    [0x00 as f32 / 255.0, 0xDA as f32 / 255.0, 0x6D as f32 / 255.0], // #00DA6D
    [0x1D as f32 / 255.0, 0x3B as f32 / 255.0, 0x8B as f32 / 255.0], // #1D3B8B
    [0x7C as f32 / 255.0, 0x3A as f32 / 255.0, 0xED as f32 / 255.0], // #7C3AED
    [0xF4 as f32 / 255.0, 0x72 as f32 / 255.0, 0xB6 as f32 / 255.0], // #F472B6
    [0xF5 as f32 / 255.0, 0x9E as f32 / 255.0, 0x0B as f32 / 255.0], // #F59E0B
    [0x0E as f32 / 255.0, 0xA5 as f32 / 255.0, 0xE9 as f32 / 255.0], // #0EA5E9
];

/// My Avatar's exact 6 default text colors (`PhotoshootPanel.TextColors`).
const DEFAULT_TEXT_SWATCHES: [[f32; 3]; 6] = [
    [1.00, 1.00, 1.00],  // White
    [0.07, 0.07, 0.09],  // Ink
    [1.00, 0.83, 0.30],  // Gold
    [1.00, 0.36, 0.52],  // Pink
    [0.30, 0.85, 1.00],  // Sky
    [0.00, 0.855, 0.427], // Orbiters green
];

const SWATCH_SQ: f32 = 58.0;
const SWATCH_BG_W: f32 = 84.0;
const SWATCH_BG_H: f32 = 58.0;
const SWATCH_GAP: f32 = 8.0;

#[allow(clippy::too_many_arguments)]
pub(super) fn show(
    ui: &mut Ui,
    catalog: &CatalogPayload,
    state: &mut StateDto,
    style: &mut StyleUiState,
    swatches: &HashMap<SwatchKey, TextureHandle>,
    shot_colors: &[[f32; 3]],
    disabled: bool,
) -> StyleActions {
    let mut act = StyleActions::default();

    // Text tab is hidden in Ref sheet mode, matching My Avatar (`PhotoshootPanel.TextOn`).
    if state.ref_sheet_open && style.tab == StyleTab::Text {
        style.tab = StyleTab::Pose;
    }

    // Unified Style card (`ps-style` in photoshoot.uss) inside the right column's single scroll area.
    egui::Frame::new()
        .fill(theme::surface())
        .stroke(Stroke::new(1.0, theme::white(0.05)))
        .corner_radius(theme::radius(14.0))
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let w = ui.available_width().max(240.0);

            draw_style_tabs(ui, w, state, style);
            ui.add_space(9.0);

            if disabled {
                let g = ui.painter().layout_job(
                    Txt::new(
                        tr("You are using a picked image file. Return to the live camera to adjust studio settings."),
                        12.0,
                    )
                    .color(theme::fg_3())
                    .line_height(18.0)
                    .job(w - 24.0),
                );
                let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 20.0), Sense::hover());
                widgets::frame(ui.painter(), r, 12.0, theme::surface_soft());
                ui.painter().galley(r.min + vec2(12.0, 10.0), g, theme::fg_3());
                return;
            }

            // Dynamic caption row directly below the tab bar (matches `.ps-style__caption`).
            draw_style_caption(ui, w, catalog, state, style, &mut act);
            ui.add_space(8.0);

            match style.tab {
                StyleTab::Pose => draw_pose_tab(ui, w, catalog, state, swatches, &mut act),
                StyleTab::Light => draw_light_tab(ui, w, catalog, state, swatches, &mut act),
                StyleTab::Background => draw_background_tab(ui, w, catalog, state, style, swatches, &mut act),
                StyleTab::Expression => draw_expression_tab(ui, w, catalog, state, style, &mut act),
                StyleTab::Effects => draw_effects_tab(ui, w, state, style.focus, &mut act),
                StyleTab::Text => draw_text_tab(ui, w, catalog, state, style, shot_colors, &mut act),
            }
        });

    act
}

fn draw_style_tabs(ui: &mut Ui, w: f32, state: &StateDto, style: &mut StyleUiState) {
    let expr_on = !state.selected_face_blendshapes.is_empty();
    let fx_on = state.effects.active_count() > 0;
    let text_on = !state.text.value.trim().is_empty();

    let mut opts = vec![
        BarOption { value: StyleTab::Pose, label: tr("Pose"), hint: None, dot: false },
        BarOption { value: StyleTab::Light, label: tr("Light"), hint: None, dot: false },
        BarOption { value: StyleTab::Background, label: tr("Background"), hint: None, dot: false },
        BarOption { value: StyleTab::Expression, label: tr("Expression"), hint: None, dot: expr_on },
        BarOption { value: StyleTab::Effects, label: tr("Effects"), hint: None, dot: fx_on },
    ];
    if !state.ref_sheet_open {
        opts.push(BarOption { value: StyleTab::Text, label: tr("Text"), hint: None, dot: text_on });
    }

    let (bar_r, _) = ui.allocate_exact_size(vec2(w, 32.0), Sense::hover());
    let mut selected = Some(style.tab);
    if draw_segmented_bar(ui, "ps-style-tabs", bar_r, &mut selected, &opts) {
        if let Some(tab) = selected {
            style.tab = tab;
        }
    }
}

fn draw_style_caption(
    ui: &mut Ui,
    w: f32,
    catalog: &CatalogPayload,
    state: &mut StateDto,
    style: &StyleUiState,
    act: &mut StyleActions,
) {
    let caption: String = match style.tab {
        StyleTab::Pose => catalog
            .poses
            .get(state.body_pose_index)
            .map(|p| p.display_name.clone())
            .unwrap_or_default(),
        StyleTab::Light => catalog
            .lights
            .get(state.light_preset_index)
            .map(|l| l.display_name.clone())
            .unwrap_or_default(),
        StyleTab::Background if state.ref_sheet_open => tr("One plain color behind every view").into(),
        StyleTab::Background => catalog
            .backgrounds
            .get(state.background_index)
            .map(|b| if b.solid_color { tr("Color").into() } else { b.display_name.clone() })
            .unwrap_or_default(),
        StyleTab::Expression => {
            let n = state.selected_face_blendshapes.len();
            if n == 0 {
                tr("Neutral face").into()
            } else {
                tr_n("{count} expression active", "{count} expressions active", n as u64)
            }
        }
        StyleTab::Effects => {
            let n = state.effects.active_count();
            if n == 0 {
                tr("No effects: the shot as rendered. Turn on as many as you like.").into()
            } else {
                tr_n("{count} effect on", "{count} effects on", n as u64)
            }
        }
        StyleTab::Text => {
            if state.text.value.trim().is_empty() {
                tr("Add a line of text to place on the picture.").into()
            } else {
                tr("Drag the text on the preview to position it, or pull its corner handle to resize.").into()
            }
        }
    };

    let show_clear = style.tab == StyleTab::Expression && !state.selected_face_blendshapes.is_empty();
    let max_text_w = if show_clear { (w - 64.0).max(80.0) } else { w - 4.0 };
    let galley = ui
        .painter()
        .layout_job(Txt::new(&caption, 11.5).color(theme::fg_3()).line_height(15.5).job(max_text_w));
    let row_h = galley.size().y.max(18.0);
    let (row, _) = ui.allocate_exact_size(vec2(w, row_h), Sense::hover());
    ui.painter().galley(pos2(row.left() + 2.0, row.center().y - galley.size().y * 0.5), galley, theme::fg_3());

    if show_clear && draw_card_link(ui, "ps-expr-clear", row, tr("Clear"), None) {
        state.selected_face_blendshapes.clear();
        act.render = Some((false, true, true));
    }
}

// ---- Pose ---------------------------------------------------------------------------------------

fn draw_pose_tab(
    ui: &mut Ui,
    w: f32,
    catalog: &CatalogPayload,
    state: &mut StateDto,
    swatches: &HashMap<SwatchKey, TextureHandle>,
    act: &mut StyleActions,
) {
    if !catalog.has_animator {
        let msg = tr("This avatar has no Animator, so body poses cannot be applied.");
        let g = ui.painter().layout_job(Txt::new(msg, 11.5).color(theme::WARN).line_height(16.0).job(w - 22.0));
        let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 16.0), Sense::hover());
        widgets::frame(ui.painter(), r, 10.0, theme::alpha(theme::WARN, 0.10));
        ui.painter().galley(r.min + vec2(11.0, 8.0), g, theme::WARN);
        ui.add_space(8.0);
    }

    let total_tiles = catalog.poses.len() + 1; // +1 for "+" add tile
    let cols = swatch_columns(w, SWATCH_SQ, SWATCH_GAP);
    let rows = total_tiles.div_ceil(cols);
    let grid_h = rows as f32 * SWATCH_SQ + (rows.saturating_sub(1) as f32) * SWATCH_GAP;
    let (grid, _) = ui.allocate_exact_size(vec2(w, grid_h), Sense::hover());

    let clip = ui.clip_rect();
    let mut visible_keys = Vec::new();

    for (i, pose) in catalog.poses.iter().enumerate() {
        let r = tile_rect(grid, i, cols, SWATCH_SQ, SWATCH_SQ, SWATCH_GAP);
        let key = SwatchKey::pose(pose);
        if r.intersects(clip) {
            visible_keys.push(key.clone());
        }
        let selected = state.body_pose_index == i;
        let tex = swatches.get(&key);
        let (clicked, removed) = draw_swatch_tile(
            ui,
            ("ps-pose", &key.id),
            r,
            &pose.display_name,
            tex,
            SwatchFit::Contain { pad: 4.0 },
            None,
            Some(icons::PERSON_ARMS_SPREAD),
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

    let add_r = tile_rect(grid, catalog.poses.len(), cols, SWATCH_SQ, SWATCH_SQ, SWATCH_GAP);
    if draw_add_tile(ui, "ps-add-pose", add_r, tr("Add pose")) {
        act.add_pose = true;
    }

    act.visible_swatches = Some((SwatchKind::Pose, visible_keys));
}

// ---- Light --------------------------------------------------------------------------------------

fn draw_light_tab(
    ui: &mut Ui,
    w: f32,
    catalog: &CatalogPayload,
    state: &mut StateDto,
    swatches: &HashMap<SwatchKey, TextureHandle>,
    act: &mut StyleActions,
) {
    let cols = swatch_columns(w, SWATCH_SQ, SWATCH_GAP);
    let rows = catalog.lights.len().div_ceil(cols).max(1);
    let grid_h = rows as f32 * SWATCH_SQ + (rows.saturating_sub(1) as f32) * SWATCH_GAP;
    let (grid, _) = ui.allocate_exact_size(vec2(w, grid_h), Sense::hover());

    let clip = ui.clip_rect();
    let mut visible_keys = Vec::new();

    for (i, light) in catalog.lights.iter().enumerate() {
        let r = tile_rect(grid, i, cols, SWATCH_SQ, SWATCH_SQ, SWATCH_GAP);
        let key = SwatchKey::light(light, i);
        if r.intersects(clip) {
            visible_keys.push(key.clone());
        }
        let selected = state.light_preset_index == i;
        let tex = swatches.get(&key);
        let (clicked, _) = draw_swatch_tile(
            ui,
            ("ps-light", &key.id),
            r,
            &light.display_name,
            tex,
            SwatchFit::Contain { pad: 5.0 },
            None,
            Some(icons::SUN),
            selected,
            false,
            false,
        );
        if clicked && state.light_preset_index != i {
            state.light_preset_index = i;
            act.render = Some((false, false, false));
        }
    }

    act.visible_swatches = Some((SwatchKind::Light, visible_keys));

    // Environment light slider row directly below the light grid (matches `.ps-light__ambient`).
    ui.add_space(10.0);
    let (row, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
    let (changed, dragging) = draw_inline_slider_row(
        ui,
        "ps-ambient",
        row,
        tr("Environment light"),
        Some(tr("How much the surrounding light brightens the avatar, over the preset's own (100%).")),
        &mut state.ambient_intensity,
        0.0..=MAX_AMBIENT,
        false,
        |v| format!("{:.0}%", v * 100.0),
    );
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
    swatches: &HashMap<SwatchKey, TextureHandle>,
    act: &mut StyleActions,
) {
    if state.ref_sheet_open {
        let (changed, dragging) = draw_inline_color_picker(
            ui,
            w,
            "ps-ref-bg-color",
            &mut state.ref_sheet_background,
            DEFAULT_REFSHEET_BG,
            &mut style.hex_bg,
            true,
            112.0,
        );
        if changed {
            act.render = Some((dragging, false, false));
        }
        return;
    }

    let total_tiles = catalog.backgrounds.len() + 1;
    let cols = swatch_columns(w, SWATCH_BG_W, SWATCH_GAP);
    let rows = total_tiles.div_ceil(cols);
    let grid_h = rows as f32 * SWATCH_BG_H + (rows.saturating_sub(1) as f32) * SWATCH_GAP;
    let (grid, _) = ui.allocate_exact_size(vec2(w, grid_h), Sense::hover());

    let clip = ui.clip_rect();
    let mut visible_keys = Vec::new();

    for (i, bg) in catalog.backgrounds.iter().enumerate() {
        let r = tile_rect(grid, i, cols, SWATCH_BG_W, SWATCH_BG_H, SWATCH_GAP);
        let key = SwatchKey::background(bg, i);
        if !bg.solid_color && r.intersects(clip) {
            visible_keys.push(key.clone());
        }
        let selected = state.background_index == i;
        let tex = if bg.solid_color { None } else { swatches.get(&key) };
        let fill = bg.solid_color.then(|| rgba_to_c32(state.background_color));
        let label = if bg.solid_color { tr("Color") } else { bg.display_name.as_str() };
        let (clicked, removed) = draw_swatch_tile(
            ui,
            ("ps-bg", &key.id),
            r,
            label,
            tex,
            SwatchFit::Cover,
            fill,
            Some(icons::IMAGE),
            selected,
            bg.custom,
            false,
        );
        if removed {
            act.remove_background = Some(bg.asset_path.clone());
        } else if clicked && state.background_index != i {
            state.background_index = i;
            act.render = Some((false, false, false));
        }
    }

    let add_r = tile_rect(grid, catalog.backgrounds.len(), cols, SWATCH_BG_W, SWATCH_BG_H, SWATCH_GAP);
    if draw_add_tile(ui, "ps-add-bg", add_r, tr("Add image")) {
        act.add_background = true;
    }

    act.visible_swatches = Some((SwatchKind::Background, visible_keys));

    // Inline solid color picker when the solid color slot is selected (matches My Avatar).
    let solid_selected = catalog.backgrounds.get(state.background_index).is_none_or(|b| b.solid_color);
    if solid_selected {
        ui.add_space(8.0);
        let (changed, dragging) = draw_inline_color_picker(
            ui,
            w,
            "ps-bg-color",
            &mut state.background_color,
            DEFAULT_BG_COLOR,
            &mut style.hex_bg,
            true,
            112.0,
        );
        if changed {
            act.render = Some((dragging, false, false));
        }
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
        let g = ui.painter().layout_job(Txt::new(msg, 12.0).color(theme::fg_3()).line_height(17.0).job(w - 4.0));
        let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 8.0), Sense::hover());
        ui.painter().galley(r.min + vec2(2.0, 2.0), g, theme::fg_3());
        return;
    }

    if catalog.blendshapes.len() > 12 {
        widgets::search_field_clearable(ui, "ps-expr-search", &mut style.expression_query, tr("Filter expressions…"), w);
        ui.add_space(8.0);
    }

    let q = style.expression_query.trim().to_lowercase();
    let filtered: Vec<(&str, String)> = catalog
        .blendshapes
        .iter()
        .filter(|b| q.is_empty() || b.name.to_lowercase().contains(&q))
        .map(|b| {
            let label = if b.renderer_count > 1 {
                format!("{} ({})", b.name, b.renderer_count)
            } else {
                b.name.clone()
            };
            (b.name.as_str(), label)
        })
        .collect();

    if filtered.is_empty() {
        widgets::text(
            ui.painter(),
            ui.cursor().min + vec2(2.0, 10.0),
            Align2::LEFT_CENTER,
            &Txt::new(tr("No matching expressions."), 11.5).color(theme::fg_3()),
        );
        ui.add_space(22.0);
        return;
    }

    // Wrapped flow of My Avatar pill chips (`height: 26px`, `radius: 13px`).
    let mut row_x = 0.0_f32;
    let gap = 6.0;
    let chip_h = 26.0;
    let mut rows: Vec<Vec<(&str, String, f32)>> = vec![vec![]];
    for (name, label) in filtered {
        let tw = widgets::text_size(ui, &Txt::new(&label, 11.5).weight(weight::MEDIUM)).x + 24.0;
        let cw = tw.min(w);
        if row_x > 0.0 && row_x + cw > w {
            rows.push(vec![]);
            row_x = 0.0;
        }
        rows.last_mut().unwrap().push((name, label, cw));
        row_x += cw + gap;
    }

    let total_h = rows.len() as f32 * chip_h + (rows.len().saturating_sub(1) as f32) * gap;
    let (area, _) = ui.allocate_exact_size(vec2(w, total_h), Sense::hover());

    for (ri, row) in rows.iter().enumerate() {
        let mut x = area.left();
        let y = area.top() + ri as f32 * (chip_h + gap);
        for (name, label, cw) in row {
            let r = Rect::from_min_size(pos2(x, y), vec2(*cw, chip_h));
            let active = state.selected_face_blendshapes.iter().any(|s| s.eq_ignore_ascii_case(name));
            let id = Id::unique(("ps-expr", *name));
            let resp = ui.interact(r, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let hover = anim::toggle(ui.ctx(), id.with("h"), resp.hovered(), Spring::SNAPPY);
            let fill = if active {
                theme::alpha(theme::accent(), 0.16 + 0.04 * hover)
            } else {
                theme::mix(theme::ink_900(), theme::ink_750(), hover)
            };
            let border = if active {
                theme::accent()
            } else {
                theme::white(0.14 + 0.14 * hover)
            };
            ui.painter().rect_filled(r, theme::radius(13.0), fill);
            ui.painter().rect_stroke(r, theme::radius(13.0), Stroke::new(1.0, border), StrokeKind::Inside);
            let fg = if active { Color32::WHITE } else { theme::fg_2() };
            widgets::text_truncated(
                ui.painter(),
                pos2(r.left() + 12.0, r.center().y),
                Align2::LEFT_CENTER,
                &Txt::new(label, 11.5).weight(if active { weight::SEMIBOLD } else { weight::MEDIUM }).color(fg),
                cw - 24.0,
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

// ---- Effects (compact My Avatar table: switch + name + slider + value on ONE line) --------------

fn draw_effects_tab(ui: &mut Ui, w: f32, state: &mut StateDto, focus: Option<f32>, act: &mut StyleActions) {
    let fx = &mut state.effects;

    draw_effect_table_row(
        ui,
        w,
        "ps-fx-bloom",
        tr("Bloom"),
        None,
        Some(&mut fx.bloom.on),
        &mut fx.bloom.amount,
        0.0..=3.0,
        false,
        true,
        0.0,
        |v| format!("{:.0}%", (v * 100.0).round()),
        act,
    );

    // Comic (Halftone): binary toggle + Tones slider (2..12), plus indented Dots sub-row (matches PhotoshootPanel.Style.cs)
    let mut tones = fx.comic_colors.clamp(2, 12) as f32;
    let prev_tones = tones;
    draw_effect_table_row(
        ui,
        w,
        "ps-fx-comic",
        tr("Comic halftone"),
        Some(tr("How many tones the flat colors have.")),
        Some(&mut fx.halftone.on),
        &mut tones,
        2.0..=12.0,
        true,
        true,
        0.0,
        |v| tr!("{count} colors", count = v.round() as i32),
        act,
    );
    if (tones - prev_tones).abs() > 0.1 {
        fx.comic_colors = tones.round().clamp(2.0, 12.0) as i32;
    }

    let comic_on = fx.halftone.on;
    draw_effect_table_row(
        ui,
        w,
        "ps-fx-dots",
        tr("Dots"),
        Some(tr("A print screen of ink dots over the comic, larger in the shade.")),
        Some(&mut fx.comic_dots),
        &mut fx.comic_dot_size,
        0.0..=1.0,
        false,
        comic_on,
        22.0,
        |v| format!("{:.0} px", comic_dot_px(v)),
        act,
    );

    // Ink bleed and Pencil (as the editor's layers of the same names), when the Toolkit has them: a switch with the main
    // amount, then their other settings in indented rows, shown dimmed while the effect is off as Dots is (matches
    // PhotoshootPanel.Style.cs).
    if let Some(ink) = fx.ink_bleed.as_mut() {
        draw_effect_table_row(
            ui,
            w,
            "ps-fx-ink",
            tr("Ink bleed"),
            Some(tr("How far the ink bleeds into the paper.")),
            Some(&mut ink.on),
            &mut ink.amount,
            0.0..=1.0,
            false,
            true,
            0.0,
            |v| format!("{:.0}%", (v * 100.0).round()),
            act,
        );
        let on = ink.on;
        draw_effect_table_row(ui, w, "ps-fx-ink-amount", tr("Ink"), Some(tr("More ink takes in lighter parts too.")), None, &mut fx.ink_threshold, 0.2..=0.9, false, on, 22.0, |v| format!("{:.0}%", (v * 100.0).round()), act);
        draw_effect_table_row(ui, w, "ps-fx-ink-grain", tr("Paper grain"), None, None, &mut fx.ink_grain, 0.0..=1.0, false, on, 22.0, |v| format!("{:.0}%", (v * 100.0).round()), act);
        draw_ink_colors(ui, w, "ps-fx-ink-colors", &mut fx.ink_colors, on, act);
    }
    if let Some(pencil) = fx.pencil.as_mut() {
        draw_effect_table_row(
            ui,
            w,
            "ps-fx-pencil",
            tr("Pencil"),
            Some(tr("Hatching shades with strokes; at zero the shading is smooth.")),
            Some(&mut pencil.on),
            &mut pencil.amount,
            0.0..=1.0,
            false,
            true,
            0.0,
            |v| format!("{:.0}%", (v * 100.0).round()),
            act,
        );
        let on = pencil.on;
        draw_effect_table_row(ui, w, "ps-fx-pencil-outline", tr("Outlines"), None, None, &mut fx.pencil_outline, 0.0..=1.0, false, on, 22.0, |v| format!("{:.0}%", (v * 100.0).round()), act);
        draw_effect_table_row(ui, w, "ps-fx-pencil-dark", tr("Darkness"), None, None, &mut fx.pencil_darkness, 0.0..=1.0, false, on, 22.0, |v| format!("{:.0}%", (v * 100.0).round()), act);
        draw_ink_colors(ui, w, "ps-fx-pencil-colors", &mut fx.pencil_colors, on, act);
    }

    draw_effect_table_row(
        ui,
        w,
        "ps-fx-ao",
        tr("Ambient occlusion"),
        None,
        Some(&mut fx.ambient_occlusion.on),
        &mut fx.ambient_occlusion.amount,
        0.0..=3.0,
        false,
        true,
        0.0,
        |v| format!("{:.0}%", (v * 100.0).round()),
        act,
    );
    draw_effect_table_row(
        ui,
        w,
        "ps-fx-dof",
        tr("Depth of field"),
        fx.lens.is_some().then(|| tr("How wide the lens is open: the wider, the more blurred what is out of focus.")),
        Some(&mut fx.depth_of_field.on),
        &mut fx.depth_of_field.amount,
        0.0..=3.0,
        false,
        true,
        0.0,
        |v| format!("{:.0}%", (v * 100.0).round()),
        act,
    );
    if let Some(lens) = fx.lens.as_mut().filter(|_| fx.depth_of_field.on) {
        draw_lens_settings(ui, w, lens, focus, !state.ref_sheet_open, act);
    }
    draw_effect_table_row(
        ui,
        w,
        "ps-fx-ca",
        tr("Chromatic aberration"),
        None,
        Some(&mut fx.chromatic_aberration.on),
        &mut fx.chromatic_aberration.amount,
        0.0..=3.0,
        false,
        true,
        0.0,
        |v| format!("{:.0}%", (v * 100.0).round()),
        act,
    );
    draw_effect_table_row(
        ui,
        w,
        "ps-fx-grain",
        tr("Grain"),
        None,
        Some(&mut fx.grain.on),
        &mut fx.grain.amount,
        0.0..=1.0,
        false,
        true,
        0.0,
        |v| format!("{:.0}%", (v * 100.0).round()),
        act,
    );
    draw_effect_table_row(
        ui,
        w,
        "ps-fx-lens",
        tr("Lens distortion"),
        None,
        Some(&mut fx.lens_distortion.on),
        &mut fx.lens_distortion.amount,
        0.0..=1.0,
        false,
        true,
        0.0,
        |v| format!("{:.0}%", (v * 100.0).round()),
        act,
    );
    draw_effect_table_row(
        ui,
        w,
        "ps-fx-vignette",
        tr("Vignette"),
        Some(tr("Above zero the edges darken, below zero they brighten.")),
        Some(&mut fx.vignette.on),
        &mut fx.vignette.amount,
        -1.0..=1.0,
        false,
        true,
        0.0,
        |v| format!("{:.0}%", (v * 100.0).round()),
        act,
    );
}

/// Depth of field's focus and lens, open under its switch while it is on: as the 3D capture's edit has them.
///
/// `picture`: false on the reference sheet, which always focuses on the avatar (its cameras stand elsewhere).
fn draw_lens_settings(ui: &mut Ui, w: f32, lens: &mut LensDto, focus: Option<f32>, picture: bool, act: &mut StyleActions) {
    use crate::pages::editor::distance_text;
    use orbiters_ui::photo::blur::Aperture;
    // In line with the names of the settings below.
    let (indent, row) = (66.0, 22.0);
    let percent = |v: f32| format!("{:.0}%", (v * 100.0).round());
    let inner = w - indent;
    let before = lens.clone();
    let mut boxed = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(indent);
            ui.vertical(|ui| {
                ui.set_width(inner);
                add(ui);
            });
        });
    };
    let named = |ui: &mut Ui, name: &str| {
        let (r, _) = ui.allocate_exact_size(vec2(inner, 22.0), Sense::hover());
        widgets::text_truncated(ui.painter(), pos2(r.left(), r.center().y + 1.0), Align2::LEFT_CENTER, &Txt::new(name, 10.5).weight(weight::MEDIUM).color(theme::fg_2()), inner);
    };
    let paragraph = |ui: &mut Ui, text: &str| {
        let g = ui.painter().layout_job(Txt::new(text, 10.5).color(theme::fg_3()).line_height(15.5).job(inner));
        let (r, _) = ui.allocate_exact_size(vec2(inner, g.size().y), Sense::hover());
        ui.painter().galley(r.min, g, theme::fg_3());
    };

    ui.add_space(4.0);
    boxed(ui, &mut |ui| {
        if !picture {
            return;
        }
        named(ui, tr("Focus"));
        let options = [
            SegOption::new(FOCUS_EYES, tr_ctx("photoshoot-focus", "Eyes")),
            SegOption::new(FOCUS_POINT, tr_ctx("photoshoot-focus", "Point")),
            SegOption::new(FOCUS_DISTANCE, tr("Distance")),
        ];
        if widgets::segmented(ui, "ps-fx-dof-focus", &mut lens.focus, &options, true) && lens.focus == FOCUS_DISTANCE {
            // From where it was: the picture stays as it is until the slider moves.
            lens.distance = focus.unwrap_or(lens.distance).clamp(MIN_FOCUS_DISTANCE, MAX_FOCUS_DISTANCE);
        }
        ui.add_space(6.0);
        if lens.focus != FOCUS_POINT {
            return;
        }
        paragraph(ui, tr("Drag the focus dot on the picture: what lies under it stays sharp, and the focus follows it as you move around."));
        if let Some(d) = focus {
            ui.add_space(3.0);
            paragraph(ui, &tr!("Focused at {distance}.", distance = distance_text(d)));
        }
        ui.add_space(7.0);
        let (buttons, _) = ui.allocate_exact_size(vec2(inner, 30.0), Sense::hover());
        let centre = Button::new(tr("Centre it")).icon(icons::CROSSHAIR).variant(Variant::Secondary).size(Size::Sm).enabled(lens.point != [0.5, 0.5]).id_salt("ps-fx-dof-centre");
        let cw = centre.desired_width(ui).min(inner);
        if widgets::activated(&centre.show_at(ui, Rect::from_min_size(buttons.min, vec2(cw, 30.0)))) {
            lens.point = [0.5, 0.5];
        }
        if let Some(d) = focus {
            let keep = Button::new(tr("Keep this distance")).variant(Variant::Secondary).size(Size::Sm).id_salt("ps-fx-dof-keep");
            let kw = keep.desired_width(ui).min(inner - cw - 8.0);
            if widgets::activated(&keep.show_at(ui, Rect::from_min_size(buttons.min + vec2(cw + 8.0, 0.0), vec2(kw, 30.0)))) {
                lens.focus = FOCUS_DISTANCE;
                lens.distance = d.clamp(MIN_FOCUS_DISTANCE, MAX_FOCUS_DISTANCE);
            }
        }
        ui.add_space(4.0);
    });
    if picture && lens.focus == FOCUS_DISTANCE {
        // Along the log of the distance: as fine near the camera as far from it. From 0, where the slider's fill starts.
        let mut t = (lens.distance.clamp(MIN_FOCUS_DISTANCE, MAX_FOCUS_DISTANCE) / MIN_FOCUS_DISTANCE).ln();
        let was = t;
        let metres = |t: f32| MIN_FOCUS_DISTANCE * t.exp();
        let most = (MAX_FOCUS_DISTANCE / MIN_FOCUS_DISTANCE).ln();
        draw_effect_table_row(ui, w, "ps-fx-dof-distance", tr("Distance"), None, None, &mut t, 0.0..=most, false, true, row, |t| distance_text(metres(t)), act);
        if t != was {
            lens.distance = metres(t);
        }
    }

    boxed(ui, &mut |ui| {
        ui.add_space(4.0);
        named(ui, tr("Blur"));
        let mut shaped = lens.shape > 0;
        let options = [SegOption::new(false, tr("Gaussian")), SegOption::new(true, tr("Lens"))];
        if widgets::segmented(ui, "ps-fx-dof-lens", &mut shaped, &options, true) {
            lens.shape = shaped as i32;
        }
        if lens.shape > 0 {
            ui.add_space(6.0);
            let chosen = Aperture::ALL[(lens.shape as usize - 1).min(Aperture::ALL.len() - 1)];
            if let Some(picked) = crate::pages::appearance::shape_row(ui, "ps-fx-dof-shape", chosen, inner) {
                lens.shape = Aperture::ALL.iter().position(|a| *a == picked).unwrap_or(0) as i32 + 1;
            }
        }
        ui.add_space(4.0);
    });
    if *lens != before {
        act.render = act.render.or(Some((false, false, false)));
    }
    draw_effect_table_row(ui, w, "ps-fx-dof-near", tr("Foreground"), None, None, &mut lens.near, 0.0..=1.0, false, true, row, percent, act);
    draw_effect_table_row(ui, w, "ps-fx-dof-far", tr("Background"), None, None, &mut lens.far, 0.0..=1.0, false, true, row, percent, act);
    draw_effect_table_row(ui, w, "ps-fx-dof-bokeh", tr("Bokeh"), Some(tr("How much lights out of focus stand out.")), None, &mut lens.bokeh, 0.0..=1.0, false, true, row, percent, act);
}

/// The ink and paper of Ink bleed or Pencil (0 black ink, 1 blue, 2 violet, 3 light on dark), as the editor offers them:
/// a tile of each pair, the chosen one ringed, in an indented row.
fn draw_ink_colors(ui: &mut Ui, w: f32, salt: &'static str, chosen: &mut i32, enabled: bool, act: &mut StyleActions) {
    use orbiters_ui::photo::InkColors;
    let row_h = 33.0;
    let (row, _) = ui.allocate_exact_size(vec2(w, row_h), Sense::hover());
    ui.painter().line_segment([pos2(row.left() + 22.0, row.bottom()), pos2(row.right(), row.bottom())], Stroke::new(1.0, theme::white(0.04)));
    let (tile, gap) = (vec2(30.0, 22.0), 7.0);
    let left = row.left() + 22.0 + 34.0 + 10.0;
    let rgb = |c: [u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
    let current = InkColors::ALL[(*chosen).clamp(0, InkColors::ALL.len() as i32 - 1) as usize];
    for (i, c) in InkColors::ALL.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(left + i as f32 * (tile.x + gap), row.center().y - tile.y * 0.5), tile);
        let id = ui.scope_id().with((salt, i));
        let resp = ui.interact(cell, id, if enabled { Sense::click() } else { Sense::hover() });
        let hover = anim::toggle(ui.ctx(), id.with("h"), enabled && resp.hovered(), Spring::SNAPPY);
        let (ink, paper) = c.colors();
        let rgb = |c: [u8; 3]| if enabled { rgb(c) } else { theme::alpha(rgb(c), 0.35) };
        let p = ui.painter();
        // (Colours to choose stay those colours in any look: here, and in the pickers below.)
        retro::keep(p, cell);
        p.rect_filled(cell, theme::radius(6.0), rgb(paper));
        p.rect_stroke(cell, theme::radius(6.0), Stroke::new(1.0, theme::white(0.14 + 0.1 * hover)), StrokeKind::Inside);
        let y = cell.center().y;
        let stroke = vec![pos2(cell.left() + 7.0, y + 3.5), pos2(cell.center().x - 2.0, y - 3.5), pos2(cell.center().x + 3.0, y + 3.0), pos2(cell.right() - 7.0, y - 3.5)];
        p.add(Shape::line(stroke, Stroke::new(2.2, rgb(ink))));
        if *c == current {
            let ring = if enabled { theme::accent() } else { theme::alpha(theme::accent(), 0.35) };
            p.rect_stroke(cell.expand(2.5), theme::radius(8.0), Stroke::new(2.0, ring), StrokeKind::Outside);
        }
        if enabled && widgets::pressed(&resp) && *c != current {
            *chosen = i as i32;
            act.render = Some((false, false, false));
        }
        if enabled {
            let _ = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(c.name());
        }
    }
    let x = left + InkColors::ALL.len() as f32 * (tile.x + gap) + 2.0;
    let color = if enabled { theme::fg_2() } else { theme::fg_4() };
    widgets::text_truncated(ui.painter(), pos2(x, row.center().y), Align2::LEFT_CENTER, &Txt::new(current.name(), 10.5).color(color), (row.right() - x).max(0.0));
}

#[allow(clippy::too_many_arguments)]
fn draw_effect_table_row(
    ui: &mut Ui,
    w: f32,
    salt: &'static str,
    label: &str,
    tooltip: Option<&str>,
    on: Option<&mut bool>,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    whole: bool,
    row_enabled: bool,
    indent: f32,
    format: impl Fn(f32) -> String,
    act: &mut StyleActions,
) {
    let row_h = if indent > 0.0 { 29.0 } else { 33.0 };
    let (row, _) = ui.allocate_exact_size(vec2(w, row_h), Sense::hover());

    // Subtle bottom hairline divider (`rgba(255,255,255,0.04)`).
    ui.painter().line_segment(
        [pos2(row.left() + indent, row.bottom()), pos2(row.right(), row.bottom())],
        Stroke::new(1.0, theme::white(0.04)),
    );

    // A setting of the effect above (no switch of its own) lines up with the switched rows' names.
    let sw_r = Rect::from_min_size(pos2(row.left() + indent, row.top()), vec2(34.0, row_h));
    let mut always = true;
    let switched = on.is_some();
    let on = on.unwrap_or(&mut always);
    if switched && draw_compact_toggle(ui, (salt, "sw"), sw_r, on, row_enabled) {
        act.render = Some((false, false, false));
    }

    let val_w = 54.0;
    let slider_w = (w * 0.30).clamp(96.0, 134.0);
    let slider_r = Rect::from_min_size(
        pos2(row.right() - val_w - slider_w - 6.0, row.center().y - 10.0),
        vec2(slider_w, 20.0),
    );
    let name_left = sw_r.right() + 10.0;
    let name_w = (slider_r.left() - name_left - 8.0).max(40.0);
    let name_r = Rect::from_min_size(pos2(name_left, row.top()), vec2(name_w, row_h));

    // Clicking the effect name toggles it too (matches PhotoshootPanel.Style.cs:176).
    let name_resp = ui.interact(name_r, ui.scope_id().with((salt, "lbl")), if row_enabled && switched { Sense::click() } else { Sense::hover() });
    if row_enabled && switched && widgets::pressed(&name_resp) {
        *on = !*on;
        act.render = Some((false, false, false));
    }
    if row_enabled && switched {
        let _ = name_resp.on_hover_cursor(CursorIcon::PointingHand);
    }

    let active = row_enabled && *on;
    let font_size = if indent > 0.0 { 10.5 } else { 11.5 };
    let name_color = if !row_enabled {
        theme::fg_4()
    } else if active {
        theme::fg()
    } else {
        theme::fg_3()
    };
    widgets::text_truncated(
        ui.painter(),
        pos2(name_r.left(), name_r.center().y),
        Align2::LEFT_CENTER,
        &Txt::new(label, font_size).weight(if active { weight::MEDIUM } else { weight::REGULAR }).color(name_color),
        name_w,
    );

    let (changed, dragging) = draw_effect_slider(ui, (salt, "sl"), slider_r, value, range, whole, active, tooltip);
    if changed {
        act.render = Some((dragging, false, false));
    }

    let val_color = if active { theme::fg_2() } else { theme::fg_4() };
    widgets::text_truncated(
        ui.painter(),
        pos2(row.right(), row.center().y),
        Align2::RIGHT_CENTER,
        &Txt::new(format(*value), 10.5).color(val_color),
        val_w,
    );
}

// ---- Text (matches PhotoshootPanel.Text.cs order & look) ----------------------------------------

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
    // 1. Text line input + circular clear button
    let clear_w = 32.0;
    let (row, _) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
    let field_r = Rect::from_min_size(row.min, vec2((w - clear_w).max(120.0), 34.0));
    let mut fu = ui.new_child(UiBuilder::new().max_rect(field_r).id_salt("ps-text-input-u"));
    let resp = widgets::text_field(
        &mut fu,
        "ps-text-input",
        &mut state.text.value,
        tr("Write a line on the picture…"),
        field_r.width(),
        false,
    );
    if resp.changed() {
        act.render = Some((false, false, false));
    }
    let cr = Rect::from_min_size(pos2(row.right() - 26.0, row.center().y - 13.0), vec2(26.0, 26.0));
    if widgets::activated(&IconButton::new(icons::X, mark("Clear text")).size(26.0, 12.0).id_salt("ps-text-clear").show_at(ui, cr)) {
        if !state.text.value.is_empty() {
            state.text.value.clear();
            act.render = Some((false, false, false));
        }
    }

    // 2. Font grid: 3 columns, sample ("Aa" or current line) + small font name underneath (`.ps-font`)
    if !catalog.fonts.is_empty() {
        ui.add_space(10.0);
        let sample: String = if state.text.value.trim().is_empty() {
            "Aa".into() // i18n: not shown (typographic specimen)
        } else {
            let trimmed = state.text.value.trim();
            if trimmed.chars().count() > 12 {
                format!("{}…", trimmed.chars().take(11).collect::<String>())
            } else {
                trimmed.to_string()
            }
        };

        let cols = 3usize;
        let gap = 7.0;
        let cell_w = ((w - gap * (cols as f32 - 1.0)) / cols as f32).floor().max(80.0);
        let cell_h = 54.0;
        let rows = catalog.fonts.len().div_ceil(cols);
        let grid_h = rows as f32 * cell_h + (rows.saturating_sub(1) as f32) * gap;
        let (grid, _) = ui.allocate_exact_size(vec2(w, grid_h), Sense::hover());

        for (i, font) in catalog.fonts.iter().enumerate() {
            let r = tile_rect(grid, i, cols, cell_w, cell_h, gap);
            let selected = state.text.font == font.asset_path || (state.text.font.is_empty() && i == 0);
            let id = Id::unique(("ps-font", i));
            let resp = ui.interact(r, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(&font.family_name);
            let hover = anim::toggle(ui.ctx(), id.with("h"), resp.hovered(), Spring::SNAPPY);
            // My Avatar marks the chosen font by its green-tinted card alone (`.ps-font--selected`), no ring.
            let fill = if selected {
                theme::mix(theme::ink_750(), theme::accent(), 0.16)
            } else {
                theme::mix(theme::ink_750(), theme::ink_700(), hover)
            };
            let border = if selected {
                Stroke::NONE
            } else if hover > 0.02 {
                Stroke::new(1.5, theme::white(0.22 * hover))
            } else {
                Stroke::NONE
            };
            ui.painter().rect_filled(r, theme::radius(14.0), orbiters_ui::retro::chosen(fill, f32::from(selected)));
            if border.width > 0.0 {
                ui.painter().rect_stroke(r, theme::radius(14.0), border, StrokeKind::Inside);
            }

            // The font's own letters (as in My Avatar), while its family is loaded and has every letter of the sample.
            let own = style.fonts.get(&font.asset_path).map(|family| egui::FontId::new(18.0, family.clone())).filter(|id| {
                ui.ctx().fonts_mut(|f| f.definitions().families.contains_key(&id.family) && f.has_glyphs(id, &sample))
            });
            match own {
                Some(font_id) => {
                    let galley = ui.painter().layout_no_wrap(sample.clone(), font_id, Color32::WHITE);
                    let at = pos2(r.center().x - galley.size().x / 2.0, r.top() + 21.0 - galley.size().y / 2.0);
                    ui.painter().with_clip_rect(r.shrink(6.0).intersect(ui.clip_rect())).galley(at, galley, Color32::WHITE);
                }
                None => {
                    let sample_txt = style_font_specimen(&sample, &font.family_name);
                    widgets::text_truncated(
                        ui.painter(),
                        pos2(r.center().x, r.top() + 21.0),
                        Align2::CENTER_CENTER,
                        &sample_txt,
                        r.width() - 12.0,
                    );
                }
            }
            widgets::text_truncated(
                ui.painter(),
                pos2(r.center().x, r.bottom() - 12.0),
                Align2::CENTER_CENTER,
                &Txt::new(&font.family_name, 9.5).color(theme::fg_3()),
                r.width() - 10.0,
            );

            if widgets::pressed(&resp) {
                state.text.font = font.asset_path.clone();
                if state.text.value.trim().is_empty() {
                    state.text.value = tr("Your text").into();
                }
                act.render = Some((false, false, false));
            }
        }
    }

    // 3. Look heading + 4 visual Look preview cards (Clean, Outline, Shadow, Glow)
    ui.add_space(10.0);
    draw_text_section_label(ui, w, tr("Look"));
    ui.add_space(6.0);

    let looks = [
        ("Clean", tr("Clean"), tr("Just the letters")), // i18n: not shown (protocol enum)
        ("Outline", tr("Outline"), tr("A contrasting edge: reads on any picture")), // i18n: not shown (protocol enum)
        ("Shadow", tr("Shadow"), tr("A soft shadow under the letters")), // i18n: not shown (protocol enum)
        ("Glow", tr("Glow"), tr("Neon: the letters glow in their own color")), // i18n: not shown (protocol enum)
    ];
    let lgap = 7.0;
    let lw = ((w - lgap * 3.0) / 4.0).floor().max(56.0);
    let lh = 62.0;
    let (lrow, _) = ui.allocate_exact_size(vec2(w, lh), Sense::hover());
    let text_c = rgba_to_c32(state.text.color);

    for (i, (key, label, tip)) in looks.iter().enumerate() {
        let r = Rect::from_min_size(pos2(lrow.left() + i as f32 * (lw + lgap), lrow.top()), vec2(lw, lh));
        let selected = state.text.style.eq_ignore_ascii_case(key);
        let id = Id::unique(("ps-look-card", *key));
        let resp = ui.interact(r, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(*tip);
        let hover = anim::toggle(ui.ctx(), id.with("h"), resp.hovered(), Spring::SNAPPY);

        // Matches `.ps-text-look`: neutral slate `#3b3e46` so both white and dark text previews read clearly.
        let slate = Color32::from_rgb(0x3b, 0x3e, 0x46);
        ui.painter().rect_filled(r, theme::radius(14.0), slate);
        if selected {
            ui.painter().rect_stroke(r, theme::radius(14.0), Stroke::new(2.0, theme::accent()), StrokeKind::Inside);
        } else if hover > 0.02 {
            ui.painter().rect_stroke(r, theme::radius(14.0), Stroke::new(1.5, theme::white(0.22 * hover)), StrokeKind::Inside);
        }

        // Visual "Aa" preview rendered with the actual chosen color and look treatment!
        retro::keep(ui.painter(), Rect::from_center_size(pos2(r.center().x, r.top() + 24.0), vec2(r.width() - 8.0, 40.0)));
        draw_look_specimen(ui.painter(), pos2(r.center().x, r.top() + 26.0), key, text_c);
        widgets::text_truncated(
            ui.painter(),
            pos2(r.center().x, r.bottom() - 11.0),
            Align2::CENTER_CENTER,
            &Txt::new(*label, 9.5).color(Color32::from_rgb(0xe6, 0xe6, 0xe6)),
            r.width() - 8.0,
        );

        if widgets::pressed(&resp) && !selected {
            state.text.style = (*key).into();
            act.render = Some((false, false, false));
        }
    }

    // 4. Color heading + 6 defaults + up to 3 shot colors + inline picker (matches PhotoshootPanel.Text.cs)
    ui.add_space(10.0);
    draw_text_section_label(ui, w, tr("Color"));
    ui.add_space(6.0);
    if draw_color_swatch_row(ui, w, "ps-text-sw", &mut state.text.color, &DEFAULT_TEXT_SWATCHES, shot_colors) {
        act.render = Some((false, false, false));
    }
    ui.add_space(6.0);
    let (cc, cd) = draw_inline_color_picker(
        ui,
        w,
        "ps-text-picker",
        &mut state.text.color,
        [1.0, 1.0, 1.0, 1.0],
        &mut style.hex_text,
        false,
        88.0,
    );
    if cc {
        act.render = Some((cd, false, false));
    }

    // 5. Size slider row (matches `.ps-text-size`)
    ui.add_space(8.0);
    let (size_r, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
    let (sc, sd) = draw_inline_slider_row(
        ui,
        "ps-text-size",
        size_r,
        tr("Size"),
        Some(tr("How big the letters are. You can also pull the text's corner on the preview.")),
        &mut state.text.size,
        MIN_TEXT_SIZE..=MAX_TEXT_SIZE,
        false,
        |v| format!("{:.0}%", v * 100.0),
    );
    if sc {
        act.render = Some((sd, false, false));
    }
}

fn draw_text_section_label(ui: &mut Ui, w: f32, title: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(w, 16.0), Sense::hover());
    widgets::text(
        ui.painter(),
        pos2(r.left() + 2.0, r.center().y),
        Align2::LEFT_CENTER,
        &Txt::new(retro::caps(title), 11.0).weight(weight::SEMIBOLD).color(theme::fg_3()),
    );
}

/// Gives each font card a clean typographic specimen feel even without loading external Unity TTFs into egui.
fn style_font_specimen(sample: &str, family: &str) -> Txt {
    let lower = family.to_ascii_lowercase();
    let mut txt = Txt::new(sample, 16.0).color(Color32::WHITE);
    if lower.contains("mono") || lower.contains("code") {
        txt = txt.mono().weight(weight::BOLD);
    } else if lower.contains("plaster") || lower.contains("monoton") || lower.contains("diplomata") {
        txt = txt.weight(weight::BOLD).tracking(0.06);
    } else if lower.contains("pirata") || lower.contains("creepster") || lower.contains("matemasie") {
        txt = txt.weight(weight::SEMIBOLD);
    } else {
        txt = txt.weight(weight::MEDIUM);
    }
    txt
}

/// Draws a live visual preview of `"Aa"` in Clean, Outline, Shadow, or Glow look (matching `.ps-text-look__preview`).
fn draw_look_specimen(p: &egui::Painter, center: Pos2, look: &str, color: Color32) {
    let specimen = "Aa"; // i18n: not shown (typographic specimen)
    let luma = 0.299 * color.r() as f32 + 0.587 * color.g() as f32 + 0.114 * color.b() as f32;
    let contrast = if luma > 130.0 { Color32::from_rgb(16, 16, 20) } else { Color32::from_rgb(245, 245, 248) };

    match look {
        "Outline" => { // i18n: not shown (protocol enum)
            for (dx, dy) in [
                (-1.6, 0.0), (1.6, 0.0), (0.0, -1.6), (0.0, 1.6),
                (-1.2, -1.2), (1.2, -1.2), (-1.2, 1.2), (1.2, 1.2),
            ] {
                widgets::text(
                    p,
                    pos2(center.x + dx, center.y + dy),
                    Align2::CENTER_CENTER,
                    &Txt::new(specimen, 27.0).weight(weight::MEDIUM).color(contrast),
                );
            }
        }
        "Shadow" => { // i18n: not shown (protocol enum)
            for (dx, dy, a) in [(2.4, 2.8, 0.45), (1.4, 1.8, 0.60)] {
                widgets::text(
                    p,
                    pos2(center.x + dx, center.y + dy),
                    Align2::CENTER_CENTER,
                    &Txt::new(specimen, 27.0).weight(weight::MEDIUM).color(theme::black(a)),
                );
            }
        }
        "Glow" => { // i18n: not shown (protocol enum)
            for (r, a) in [(2.8, 0.22), (1.6, 0.38)] {
                let g = theme::alpha(color, a);
                for (dx, dy) in [(-r, 0.0), (r, 0.0), (0.0, -r), (0.0, r)] {
                    widgets::text(
                        p,
                        pos2(center.x + dx, center.y + dy),
                        Align2::CENTER_CENTER,
                        &Txt::new(specimen, 27.0).weight(weight::MEDIUM).color(g),
                    );
                }
            }
        }
        _ => {}
    }
    widgets::text(p, center, Align2::CENTER_CENTER, &Txt::new(specimen, 27.0).weight(weight::MEDIUM).color(color));
}

// ---- Reusable Swatch Tiles, Inline Slider Row, and Inline Color Picker --------------------------

#[derive(Clone, Copy)]
enum SwatchFit {
    /// Scales the icon to fit inside the square tile with inner padding (Poses, Lights).
    Contain { pad: f32 },
    /// Fills the tile edge-to-edge with aspect-preserving cover crop (Backgrounds).
    Cover,
}

fn swatch_columns(avail_w: f32, tile_w: f32, gap: f32) -> usize {
    (((avail_w + gap) / (tile_w + gap)).floor() as usize).max(1)
}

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
    tooltip: &str,
    tex: Option<&TextureHandle>,
    fit: SwatchFit,
    solid_fill: Option<Color32>,
    placeholder_icon: Option<&'static str>,
    selected: bool,
    removable: bool,
    disabled: bool,
) -> (bool, bool) {
    let id = ui.scope_id().with(salt);
    let remove_r = Rect::from_center_size(pos2(rect.right() - 4.0, rect.top() + 4.0), vec2(20.0, 20.0));
    let mut removed = false;
    let mut resp = ui.interact(rect, id, if disabled { Sense::hover() } else { Sense::click() });
    if !tooltip.is_empty() {
        resp = resp.on_hover_text(tooltip);
    }
    let hover = anim::toggle(ui.ctx(), id.with("h"), !disabled && resp.hovered(), Spring::SNAPPY);
    let p = ui.painter().clone();

    // Matches `.ps-swatch`: bg `#2f2f2f` (theme::ink_750), hover `#3a3a3a` (theme::ink_700), radius 14px.
    let tile_bg = if selected {
        theme::ink_750()
    } else {
        theme::mix(theme::ink_750(), theme::ink_700(), hover)
    };
    p.rect_filled(rect, theme::radius(14.0), tile_bg);

    let inner = rect.shrink(2.0);
    let tint = if disabled { Color32::WHITE.gamma_multiply(0.40) } else { Color32::WHITE };
    if tex.is_some() || solid_fill.is_some() {
        // (A light and a background are chosen by their colours.)
        retro::keep(&p, inner);
    }

    if let Some(t) = tex {
        match fit {
            SwatchFit::Contain { pad } => {
                let box_r = inner.shrink(pad);
                let sz = t.size_vec2();
                let draw_r = if sz.x > 0.0 && sz.y > 0.0 {
                    let s = (box_r.width() / sz.x).min(box_r.height() / sz.y);
                    Rect::from_center_size(box_r.center(), sz * s)
                } else {
                    box_r
                };
                p.image(t.id(), draw_r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
            }
            SwatchFit::Cover => {
                let uv = cover_uv(t.size_vec2(), inner.size());
                paint::squircle_texture(&p, inner, [theme::squircle(11.0); 4], t.id(), uv, tint);
            }
        }
    } else if let Some(fill) = solid_fill {
        p.rect_filled(inner, theme::radius(11.0), fill);
    } else {
        // Calm muted placeholder while a first-ever swatch is pending from the backend (no blank dark box, no per-card spinner).
        p.rect_filled(inner, theme::radius(11.0), theme::white(0.02));
        if let Some(glyph) = placeholder_icon {
            widgets::icon(&p, inner.center(), glyph, 20.0, theme::white(0.18));
        }
    }

    if selected {
        p.rect_stroke(rect, theme::radius(14.0), Stroke::new(2.0, theme::accent()), StrokeKind::Inside);
    } else if hover > 0.02 {
        p.rect_stroke(rect, theme::radius(14.0), Stroke::new(1.5, theme::white(0.22 * hover)), StrokeKind::Inside);
    }

    if removable && (resp.hovered() || ui.rect_contains_pointer(remove_r)) {
        let rm_resp = ui
            .interact(remove_r, id.with("rm"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(tr("Remove"));
        let rm_bg = if rm_resp.hovered() { theme::DANGER } else { theme::ink_750() };
        let rm_fg = if rm_resp.hovered() { Color32::from_rgb(0x1a, 0x05, 0x05) } else { Color32::WHITE };
        p.circle_filled(remove_r.center(), 9.5, rm_bg);
        p.circle_stroke(remove_r.center(), 9.5, Stroke::new(1.0, theme::white(0.18)));
        widgets::icon(&p, remove_r.center(), icons::X, 9.5, rm_fg);
        if widgets::activated(&rm_resp) {
            removed = true;
        }
    }

    let clicked = !disabled
        && !removed
        && widgets::activated(&resp.on_hover_cursor(if disabled { CursorIcon::Default } else { CursorIcon::PointingHand }));
    (clicked, removed)
}

fn cover_uv(tex_size: egui::Vec2, rect_size: egui::Vec2) -> Rect {
    if tex_size.x <= 0.0 || tex_size.y <= 0.0 || rect_size.x <= 0.0 || rect_size.y <= 0.0 {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    let src = tex_size.x / tex_size.y;
    let dst = rect_size.x / rect_size.y;
    if src > dst {
        let keep = dst / src;
        let pad = (1.0 - keep) * 0.5;
        Rect::from_min_max(pos2(pad, 0.0), pos2(1.0 - pad, 1.0))
    } else {
        let keep = src / dst;
        let pad = (1.0 - keep) * 0.5;
        Rect::from_min_max(pos2(0.0, pad), pos2(1.0, 1.0 - pad))
    }
}

fn draw_add_tile(ui: &mut Ui, salt: &'static str, rect: Rect, tooltip: &str) -> bool {
    let id = ui.scope_id().with(salt);
    let resp = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tooltip);
    let hover = anim::toggle(ui.ctx(), id.with("h"), resp.hovered(), Spring::SNAPPY);
    let p = ui.painter();
    let fill = theme::mix(theme::white(0.03), theme::alpha(theme::accent(), 0.08), hover);
    let border = theme::mix(theme::white(0.12), theme::alpha(theme::accent(), 0.50), hover);
    p.rect_filled(rect, theme::radius(14.0), fill);
    p.rect_stroke(rect, theme::radius(14.0), Stroke::new(1.0, border), StrokeKind::Inside);
    widgets::icon(p, rect.center(), icons::PLUS, 18.0, theme::mix(theme::fg_3(), theme::accent(), hover));
    widgets::activated(&resp)
}

#[allow(clippy::too_many_arguments)]
fn draw_inline_slider_row(
    ui: &mut Ui,
    salt: &'static str,
    row: Rect,
    label: &str,
    tooltip: Option<&str>,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    whole: bool,
    format: impl Fn(f32) -> String,
) -> (bool, bool) {
    let val_w = 48.0;
    let slider_w = (row.width() * 0.36).clamp(108.0, 156.0);
    let slider_r = Rect::from_min_size(
        pos2(row.right() - val_w - slider_w - 6.0, row.center().y - 10.0),
        vec2(slider_w, 20.0),
    );
    let label_w = (slider_r.left() - row.left() - 8.0).max(40.0);
    widgets::text_truncated(
        ui.painter(),
        pos2(row.left() + 2.0, row.center().y),
        Align2::LEFT_CENTER,
        &Txt::new(label, 11.5).color(theme::fg()),
        label_w,
    );
    let (changed, dragging) = draw_effect_slider(ui, salt, slider_r, value, range, whole, true, tooltip);
    widgets::text_truncated(
        ui.painter(),
        pos2(row.right(), row.center().y),
        Align2::RIGHT_CENTER,
        &Txt::new(format(*value), 11.0).color(theme::fg_2()),
        val_w,
    );
    (changed, dragging)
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
    if defaults.is_empty() && shot_colors.is_empty() {
        return false;
    }
    let (row, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
    let mut x = row.left();
    let d = 24.0;
    let gap = 6.0;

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
        retro::keep(ui.painter(), Rect::from_center_size(r.center(), vec2(d - 3.0, d - 3.0)));
        ui.painter().circle_filled(r.center(), d * 0.5 - 1.5, c);
        ui.painter().circle_stroke(
            r.center(),
            d * 0.5 - 1.0,
            Stroke::new(if active { 2.5 } else { 1.5 }, if active { theme::accent() } else { theme::white(0.16) }),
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
        ui.painter().line_segment([pos2(x + 2.0, row.top() + 4.0), pos2(x + 2.0, row.bottom() - 4.0)], Stroke::new(1.0, theme::white(0.12)));
        x += 10.0;
    }
    for (j, rgb) in shot_colors.iter().enumerate() {
        draw_one(&mut x, defaults.len() + j, *rgb, Some(tr("Color sampled from the shot")));
    }
    changed
}

/// Inline color picker matching My Avatar's `InlineColorPicker` (`ps-picker` in `photoshoot.uss`):
/// SV gradient area -> 12px Hue bar -> footer row with optional 9 curated dots, `#HEX` entry, and `Reset` link.
#[allow(clippy::too_many_arguments)]
fn draw_inline_color_picker(
    ui: &mut Ui,
    w: f32,
    salt: &'static str,
    rgba: &mut [f32; 4],
    rest: [f32; 4],
    hex_buf: &mut String,
    show_curated_dots: bool,
    sv_h: f32,
) -> (bool, bool) {
    let mut changed = false;
    let mut dragging = false;

    egui::Frame::new()
        .fill(theme::ink_900())
        .corner_radius(theme::radius(12.0))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let iw = (w - 20.0).max(160.0);

            let (mut h, mut s, mut v) = rgb_to_hsv(rgba[0], rgba[1], rgba[2]);
            let hue_mem_id = Id::unique((salt, "hue-mem"));
            if s < 1e-3 {
                h = ui.ctx().data(|d| d.get_temp::<f32>(hue_mem_id).unwrap_or(h));
            }

            // 1. SV gradient square
            let (sv_rect, _) = ui.allocate_exact_size(vec2(iw, sv_h), Sense::hover());
            retro::keep(ui.painter(), sv_rect.expand(8.0));
            paint_sv_square(ui.painter(), sv_rect, h);
            let sv_resp = ui.interact(sv_rect, Id::unique((salt, "sv")), Sense::click_and_drag()).on_hover_cursor(CursorIcon::Crosshair);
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
            ui.painter().circle_filled(sv_knob, 6.0, rgba_to_c32(*rgba));
            ui.painter().circle_stroke(sv_knob, 6.5, Stroke::new(2.0, Color32::WHITE));

            ui.add_space(10.0);

            // 2. Hue rainbow bar
            let (hue_rect, _) = ui.allocate_exact_size(vec2(iw, 12.0), Sense::hover());
            retro::keep(ui.painter(), hue_rect.expand(8.0));
            paint_hue_bar(ui.painter(), hue_rect);
            let hue_resp = ui.interact(hue_rect, Id::unique((salt, "hue")), Sense::click_and_drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
            if let (true, Some(ptr)) = (hue_resp.is_pointer_button_down_on() || hue_resp.dragged(), hue_resp.interact_pointer_pos()) {
                h = ((ptr.x - hue_rect.left()) / hue_rect.width()).clamp(0.0, 0.9999);
                ui.ctx().data_mut(|d| d.insert_temp(hue_mem_id, h));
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
            let (hr, hg, hb) = hsv_to_rgb(h, 1.0, 1.0);
            let pure_h = Color32::from_rgb((hr * 255.0) as u8, (hg * 255.0) as u8, (hb * 255.0) as u8);
            let hue_knob = pos2(hue_rect.left() + h * hue_rect.width(), hue_rect.center().y);
            ui.painter().circle_filled(hue_knob, 6.5, pure_h);
            ui.painter().circle_stroke(hue_knob, 6.5, Stroke::new(2.0, Color32::WHITE));

            ui.add_space(10.0);

            // 3. Footer row: curated dots (left) + Hex input + Reset link (right)
            let (foot, _) = ui.allocate_exact_size(vec2(iw, 28.0), Sense::hover());
            let reset_txt = Txt::new(retro::caps(tr("Reset")), 11.0).weight(weight::MEDIUM);
            let reset_w = widgets::text_size(ui, &reset_txt).x + 16.0;
            let hex_w = 80.0;

            // Reset link at far right
            if draw_card_link(ui, (salt, "reset"), foot, tr("Reset"), None) {
                *rgba = rest;
                *hex_buf = rgba_to_hex(*rgba);
                changed = true;
                dragging = false;
            }

            // Hex input beside Reset
            let hex_r = Rect::from_min_size(pos2(foot.right() - reset_w - 6.0 - hex_w, foot.center().y - 14.0), vec2(hex_w, 28.0));
            let hex_id = ui.scope_id().with((salt, "hex-field"));
            let hex_focused = ui.memory(|m| m.has_focus(hex_id));
            if !hex_focused {
                *hex_buf = rgba_to_hex(*rgba);
            }
            let mut hu = ui.new_child(UiBuilder::new().max_rect(hex_r).id_salt((salt, "hex-u")));
            let hex_resp = widgets::text_field(&mut hu, (salt, "hex-field"), hex_buf, "#303030", hex_w, true);
            if hex_resp.changed() {
                if let Some(parsed) = parse_hex(hex_buf) {
                    *rgba = parsed;
                    changed = true;
                }
            }

            // Curated circular swatches on the left of the footer
            if show_curated_dots {
                let dots_right = hex_r.left() - 8.0;
                let mut x = foot.left();
                let d = 18.0;
                let gap = 5.0;
                for (i, rgb) in CURATED_PICKER_SWATCHES.iter().enumerate() {
                    if x + d > dots_right {
                        break;
                    }
                    let dr = Rect::from_min_size(pos2(x, foot.center().y - d * 0.5), vec2(d, d));
                    let dr_resp = ui.interact(dr, Id::unique((salt, "dot", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    let c = Color32::from_rgb((rgb[0] * 255.0).round() as u8, (rgb[1] * 255.0).round() as u8, (rgb[2] * 255.0).round() as u8);
                    let active = (rgba[0] - rgb[0]).abs() < 0.03 && (rgba[1] - rgb[1]).abs() < 0.03 && (rgba[2] - rgb[2]).abs() < 0.03;
                    retro::keep(ui.painter(), Rect::from_center_size(dr.center(), vec2(d - 2.0, d - 2.0)));
                    ui.painter().circle_filled(dr.center(), d * 0.5 - 1.0, c);
                    ui.painter().circle_stroke(
                        dr.center(),
                        d * 0.5 - 0.5,
                        Stroke::new(if active { 2.0 } else { 1.0 }, if active { theme::accent() } else { theme::white(0.18) }),
                    );
                    if widgets::pressed(&dr_resp) {
                        *rgba = [rgb[0], rgb[1], rgb[2], 1.0];
                        *hex_buf = rgba_to_hex(*rgba);
                        changed = true;
                        dragging = false;
                    }
                    x += d + gap;
                }
            }
        });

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

    p.rect_stroke(rect, theme::radius(8.0), Stroke::new(1.0, theme::white(0.10)), StrokeKind::Inside);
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
    p.rect_stroke(rect, theme::radius(6.0), Stroke::new(1.0, theme::white(0.10)), StrokeKind::Inside);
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
        assert_eq!(super::comic_dot_px(0.0), 4.0);
        assert_eq!(super::comic_dot_px(0.3), 12.0);
        assert_eq!(super::comic_dot_px(1.0), 30.0);
    }
}
