//! Settings › My devices: "Unity projects", whether this computer's projects are on the Unity projects page of the
//! person's other computers and theirs on this one's (docs/devices-sync.md). Shown once there is another computer.

use super::Cx;
use crate::devices::Status;
use egui::Ui;
use orbiters_i18n::{mark, tr};
use orbiters_ui::widgets;

pub const SWITCH: &str = mark("Unity projects");
pub const WHAT_IT_DOES: &str = mark(
    "Your projects show on your other computers, hidden ones too, and can be brought from one to another, straight between them. Home shows the avatar you wear from the computer that has its project. Turned off, nothing goes across and the copies stay.",
);

/// The row, under the member's devices.
pub fn row(ui: &mut Ui, cx: &Cx, status: &Status) {
    if status.devices.is_empty() {
        return;
    }
    // The note above ends without the space of a row.
    ui.add_space(12.0);
    widgets::separator(ui);
    let mut on = cx.snap.settings.devices.share_projects;
    widgets::field(ui, tr(SWITCH), Some(tr(WHAT_IT_DOES)), 48.0, |ui| {
        if widgets::toggle(ui, "devices-share-projects", &mut on) {
            cx.ctl.patch_settings(serde_json::json!({ "devices": { "share_projects": on } }));
        }
    });
}
