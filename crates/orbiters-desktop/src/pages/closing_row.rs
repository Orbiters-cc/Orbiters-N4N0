//! Settings › Overlay & VR: what a menu does as it closes in a headset, each effect shown by the very shaders it closes with
//! (`closing_look::preview`), and the fire's colour.

use super::appearance::{choice, grid, heading, hue_bar, ink_on, named, STRIP};
use crate::closing_look::preview::{Colours, Previews, SIZE};
use crate::closing_look::{menus_color, name, says, COLOUR, STILL, TITLE, WHY};
use egui::{pos2, vec2, Color32, ColorImage, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui};
use orbiters_core::settings::{ClosingEffect, OrbitSettings};
use orbiters_i18n::{mark, tr};
use orbiters_ui::theme::weight;
use orbiters_ui::{icons, theme, widgets};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

pub const COLOUR_WHY: &str = mark("One of these, or any along the bar.");
pub const COLOUR_UNMET: &str = mark("Shown when Closing effect is “Fire”");

/// The pictures, made while the row shows.
#[derive(Default)]
pub struct State {
    previews: Previews,
    textures: [Option<(Arc<ColorImage>, TextureHandle)>; ClosingEffect::ALL.len()],
    hue: Option<f32>,
    seen: Option<u64>,
}

/// The row; whether something was chosen.
pub fn row(ui: &mut Ui, state: &mut State, orbit: &mut OrbitSettings, still: bool) -> bool {
    let mut changed = false;
    // Away for a while (another page, scrolled past): the pictures went with their device.
    let frame = ui.ctx().cumulative_frame_nr();
    if state.seen.is_some_and(|seen| frame > seen + 240) {
        *state = State::default();
    }
    heading(ui, tr(TITLE), Some(tr(if still { STILL } else { WHY })));
    let mut pointed = None;
    let mut shown = false;
    let sharp = ui.ctx().pixels_per_point();
    let all = ClosingEffect::ALL;
    let mut width = SIZE[0];
    // Two lines under the picture hold what each does, in every language.
    let min = 150.0;
    let w = ui.available_width();
    let columns = (((w + 14.0) / (min + 14.0)).floor()).clamp(1.0, all.len() as f32);
    let each = (w - 14.0 * (columns - 1.0)) / columns;
    let art_h = (each * SIZE[1] / SIZE[0]).round();
    let room = all.iter().map(|e| ui.painter().layout(says(*e).to_string(), says_font(), theme::fg_3(), each - 8.0).size().y).fold(0.0, f32::max);
    grid(ui, "orbit-closing", all.len(), min, art_h + 32.0 + room, 14.0, |ui, i, r| {
        let effect = all[i];
        shown = true;
        width = r.width();
        let art = Rect::from_min_size(r.min, vec2(r.width(), art_h));
        let on = orbit.closing == effect;
        let (resp, pressed) = choice(ui, "orbit-closing", i, art, 14.0, on, name(effect));
        if resp.hovered() || resp.has_focus() {
            pointed = Some(effect);
        }
        let p = ui.painter();
        // A dark place, as the worlds these are seen in most.
        p.rect_filled(art, theme::radius(14.0), Color32::from_rgb(13, 15, 20));
        if let Some(image) = state.previews.picture(effect) {
            let texture = match &mut state.textures[i] {
                Some((was, texture)) => {
                    if !Arc::ptr_eq(was, image) {
                        texture.set(ColorImage::clone(image), TextureOptions::LINEAR);
                        *was = image.clone();
                    }
                    texture.id()
                }
                empty => empty.insert((image.clone(), ui.ctx().load_texture("closing-effect", ColorImage::clone(image), TextureOptions::LINEAR))).1.id(),
            };
            p.image(texture, art, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        p.rect_stroke(art, theme::radius(14.0), Stroke::new(1.0, theme::white(0.1)), StrokeKind::Inside);
        named(p, r, art, name(effect), on);
        let words = p.layout(says(effect).to_string(), says_font(), theme::fg_3(), r.width() - 8.0);
        p.galley(pos2(r.left() + 4.0, art.bottom() + 28.0), words, theme::fg_3());
        if pressed {
            orbit.closing = effect;
            changed = true;
        }
    });
    if orbit.closing == ClosingEffect::Fire {
        ui.add_space(6.0);
        widgets::separator(ui);
        changed |= colour(ui, state, orbit);
    }
    if shown {
        state.seen = Some(frame);
        let colours = Colours { fire: orbit.closing_color, accent: menus_color(orbit) };
        state.previews.turn(Instant::now(), pointed, orbit.closing, colours, sharp * width / SIZE[0], still);
        if state.previews.moving() {
            ui.ctx().request_repaint();
        } else if state.previews.holding() {
            ui.ctx().request_repaint_after(crate::closing_look::preview::HELD_FOR);
        }
    }
    changed
}

fn says_font() -> egui::FontId {
    theme::font(12.0, weight::REGULAR)
}

/// The fire's colour: some to press, then any along the bar.
fn colour(ui: &mut Ui, state: &mut State, orbit: &mut OrbitSettings) -> bool {
    let mut changed = false;
    let dots = OrbitSettings::FIRES.len() as f32 * 34.0;
    widgets::field(ui, tr(COLOUR), Some(tr(COLOUR_WHY)), dots + 12.0 + 180.0, |ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 0.0);
        let (r, _) = ui.allocate_exact_size(vec2(dots, 36.0), Sense::hover());
        for (i, c) in OrbitSettings::FIRES.into_iter().enumerate() {
            let dot = Rect::from_center_size(pos2(r.left() + 17.0 + i as f32 * 34.0, r.center().y), vec2(24.0, 24.0));
            let color = Color32::from_rgb(c[0], c[1], c[2]);
            let on = orbit.closing_color == c;
            let (_, pressed) = choice(ui, "orbit-closing-color", i, dot, 12.0, on, &orbiters_ui::look::hex(color));
            // (A colour to choose stays that colour in any look.)
            orbiters_ui::retro::keep(ui.painter(), dot);
            ui.painter().circle_filled(dot.center(), 12.0, color);
            if on {
                widgets::icon(ui.painter(), dot.center(), icons::CHECK, 12.0, ink_on(color));
            }
            if pressed {
                (orbit.closing_color, state.hue) = (c, None);
                changed = true;
            }
        }
        let [red, green, blue] = orbit.closing_color;
        let set = Color32::from_rgb(red, green, blue);
        let mut hue = state.hue.unwrap_or_else(|| egui::ecolor::Hsva::from(set).h * 360.0);
        if hue_bar(ui, "orbit-closing-hue", tr(COLOUR), 180.0, strip(), set, &mut hue) {
            let c = fire(hue);
            state.hue = Some(hue);
            let c = [c.r(), c.g(), c.b()];
            changed |= orbit.closing_color != c;
            orbit.closing_color = c;
        }
    });
    changed
}

/// A fire's colour at `hue` degrees, as the headset's bar has them.
fn fire(hue: f32) -> Color32 {
    egui::ecolor::Hsva::new((hue / 360.0).clamp(0.0, 1.0), 0.8, 1.0, 1.0).into()
}

fn strip() -> &'static [Color32; STRIP] {
    static COLORS: OnceLock<[Color32; STRIP]> = OnceLock::new();
    COLORS.get_or_init(|| std::array::from_fn(|i| fire(i as f32 / STRIP as f32 * 360.0)))
}
