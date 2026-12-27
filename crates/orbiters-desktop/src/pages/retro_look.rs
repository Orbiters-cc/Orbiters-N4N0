//! Settings, Appearance: what the retro theme lets one choose ([`orbiters_ui::retro`]): its one colour, and whether pictures keep
//! theirs. Nothing of the usual look's options shows beside them, and all of those are as they were afterwards.

use super::appearance::{choice, hue_bar, ink_on, strip, strip_color};
use egui::{pos2, vec2, Rect, Sense, Ui};
use orbiters_core::appearance::AppearanceSettings;
use orbiters_i18n::tr;
use orbiters_ui::look::{self, Oklch};
use orbiters_ui::{icons, retro, widgets};

/// N4N0's green first, then the colours old screens had, and Orbiters' own violet.
const COLORS: [[u8; 3]; 6] = [orbiters_core::appearance::RETRO_COLOR, [0xff, 0xb0, 0x00], [0x35, 0xc8, 0xff], [0xff, 0x5a, 0x4f], [0xb7, 0x8a, 0xff], [0xe6, 0xe6, 0xe6]];

pub const COLOR: &str = orbiters_i18n::mark("The one color");
pub const COLOR_ABOUT: &str = orbiters_i18n::mark("Everything is drawn in it. One too dark to read is drawn a little lighter.");
pub const PICTURES: &str = orbiters_i18n::mark("Pictures keep their colors");
pub const PICTURES_ABOUT: &str = orbiters_i18n::mark("Profile pictures, worlds, photos, videos and 3D pictures. Switched off, they are drawn in the one color too.");

/// The rows; whether something was chosen.
pub fn rows(ui: &mut Ui, a: &mut AppearanceSettings) -> bool {
    let mut changed = false;
    let wide = COLORS.len() as f32 * 38.0;
    widgets::field(ui, tr(COLOR), Some(tr(COLOR_ABOUT)), wide, |ui| {
        let (r, _) = ui.allocate_exact_size(vec2(wide, 36.0), Sense::hover());
        for (i, c) in COLORS.into_iter().enumerate() {
            let dot = Rect::from_center_size(pos2(r.left() + 19.0 + i as f32 * 38.0, r.center().y), vec2(26.0, 26.0));
            let color = orbiters_ui::look::parse_hex(&format!("{:02x}{:02x}{:02x}", c[0], c[1], c[2])).unwrap_or_default();
            let name = look::hex(color);
            let chosen = a.retro_color() == c;
            let (resp, pressed) = choice(ui, "appearance-retro-color", i, dot, 13.0, chosen, &name);
            resp.on_hover_text(name);
            retro::keep(ui.painter(), dot);
            ui.painter().circle_filled(dot.center(), 13.0, color);
            if chosen {
                widgets::icon(ui.painter(), dot.center(), icons::CHECK, 13.0, ink_on(color));
            }
            if pressed {
                a.retro_color = Some(c);
                changed = true;
            }
        }
    });
    let now = egui::Color32::from_rgb(a.retro_color()[0], a.retro_color()[1], a.retro_color()[2]);
    widgets::field(ui, tr("Any color"), Some(tr("Drag along the colors, or type a code.")), 344.0, |ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 0.0);
        let held = ui.id().with("retro-code");
        let mut typed: String = ui.data(|d| d.get_temp(held)).unwrap_or_else(|| look::hex(now));
        let resp = widgets::text_field(ui, "appearance-retro-code", &mut typed, "#2be36a", 104.0, true);
        if resp.changed() {
            if let Some(c) = look::parse_hex(&typed) {
                a.retro_color = Some([c.r(), c.g(), c.b()]);
                changed = true;
            }
            ui.data_mut(|d| d.insert_temp(held, typed));
        } else if !resp.has_focus() {
            ui.data_mut(|d| d.remove::<String>(held));
        }
        ui.add_space(12.0);
        let mut hue = Oklch::of(now).h;
        if hue_bar(ui, "appearance-retro-hue", tr(COLOR), 216.0, strip(), now, &mut hue) {
            let c = strip_color(hue);
            changed |= a.retro_color() != [c.r(), c.g(), c.b()];
            a.retro_color = Some([c.r(), c.g(), c.b()]);
        }
    });
    widgets::separator(ui);
    let mut keep = a.retro_pictures();
    widgets::field(ui, tr(PICTURES), Some(tr(PICTURES_ABOUT)), 48.0, |ui| {
        if widgets::toggle(ui, "appearance-retro-pictures", &mut keep) {
            a.retro_pictures = Some(keep);
            changed = true;
        }
    });
    changed
}
