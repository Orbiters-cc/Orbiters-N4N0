//! Settings › My devices: whether this computer makes 3D views for the person's other computers, and whether it does while they play on it
//! (docs/devices-sync.md). Shown once there is another computer.

use super::Cx;
use crate::devices::Status;
use egui::Ui;
use orbiters_i18n::{mark, tr};
use orbiters_ui::widgets;

pub const SWITCH: &str = mark("Make 3D views for my other computers");
pub const WHAT_IT_DOES: &str = mark("A capture made on one of your computers can get its 3D view on this one, when this one is free. It goes straight between them.");
pub const PLAYING: &str = mark("Also while I play");
pub const PLAYING_COSTS: &str = mark("Your game may lose some FPS while this computer makes one for another.");

/// The rows, under the member's devices.
pub fn rows(ui: &mut Ui, cx: &Cx, status: &Status) {
    if status.devices.is_empty() {
        return;
    }
    let settings = &cx.snap.settings.devices;
    ui.add_space(12.0);
    widgets::separator(ui);
    let mut on = settings.accept_reconstruction;
    widgets::field(ui, tr(SWITCH), Some(tr(WHAT_IT_DOES)), 48.0, |ui| {
        if widgets::toggle(ui, "devices-make-3d", &mut on) {
            cx.ctl.patch_settings(serde_json::json!({ "devices": { "accept_reconstruction": on } }));
        }
    });
    if !settings.accept_reconstruction {
        return;
    }
    let mut playing = settings.accept_during_play;
    widgets::field(ui, tr(PLAYING), Some(tr(PLAYING_COSTS)), 48.0, |ui| {
        if widgets::toggle(ui, "devices-make-3d-playing", &mut playing) {
            cx.ctl.patch_settings(serde_json::json!({ "devices": { "accept_during_play": playing } }));
        }
    });
}
