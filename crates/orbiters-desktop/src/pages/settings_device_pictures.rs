//! Settings › My devices: "Keep a copy of everything from my other devices here" (stream P, shown only while the other
//! devices' pictures run: `experimental.device_pictures`, off). Off by default, a setting of this device; what it does now,
//! in one quiet line: copying (how far), everything here, it does not fit (nothing started), waiting for a network that is
//! not metered, paused; Pause and Resume.

use super::Cx;
use crate::devices::{Action, MirrorState, PictureAction, Status};
use egui::Ui;
use orbiters_i18n::{fill, mark, tr};
use orbiters_ui::theme;
use orbiters_ui::widgets::{self, Button, Size, Variant};
use orbiters_ui::{format, icons};

#[cfg(not(target_os = "macos"))]
const KEEP_ALL: &str = mark(
    "Pictures and 3D pictures of your other devices come here, into Documents › Orbiters › From my devices, straight from them and never through Orbiters. Nothing here is deleted when it is deleted there. It starts only when all of it fits on this computer.",
);
/// A Mac keeps them in the home folder's Orbiters, not in Documents (`paths::documents_root`: iCloud may hold Documents).
#[cfg(target_os = "macos")]
const KEEP_ALL: &str = mark(
    "Pictures and 3D pictures of your other devices come here, into your home folder › Orbiters › From my devices, straight from them and never through Orbiters. Nothing here is deleted when it is deleted there. It starts only when all of it fits on this computer.",
);

fn line(ui: &mut Ui, text: &str) {
    let g = ui.painter().layout_job(orbiters_ui::theme::Txt::new(text, 12.0).color(theme::fg_3()).line_height(18.0).job(ui.available_width()));
    let (r, _) = ui.allocate_exact_size(g.size(), egui::Sense::hover());
    ui.painter().galley(r.min, g, theme::fg_3());
}

fn bytes(n: u64) -> String {
    format::bytes(n as f64)
}

/// What it is doing now, in one line.
pub fn state_line(state: MirrorState, paused: bool) -> String {
    if paused {
        return tr("Paused").to_string();
    }
    match state {
        MirrorState::Idle => tr("Looking at what your other devices hold…").to_string(),
        MirrorState::Copying { items, of, bytes: done, of_bytes } => fill(
            tr("Copying {done} of {total} · {size_done} of {size_total}"),
            &[("done", &items.to_string()), ("total", &of.to_string()), ("size_done", &bytes(done)), ("size_total", &bytes(of_bytes))],
        ),
        MirrorState::Done { .. } => tr("Everything from your other devices is here.").to_string(),
        MirrorState::Waiting { left } => fill(tr("{count} wait for their device to be reachable directly."), &[("count", &left.to_string())]),
        MirrorState::NoRoom { needed, free } => fill(tr("It does not fit: {needed} needed, {free} free on this computer. Nothing was copied."), &[("needed", &bytes(needed)), ("free", &bytes(free))]),
        MirrorState::SizeUnknown => tr("The free space on this computer could not be read, so nothing was copied.").to_string(),
        MirrorState::Metered => tr("Waiting for a network that isn't metered").to_string(),
    }
}

/// The rows, under the member's devices.
pub fn rows(ui: &mut Ui, cx: &Cx, status: &Status, send: &dyn Fn(Action)) {
    let Some(pictures) = status.pictures.as_ref() else { return };
    widgets::separator(ui);
    let mut on = cx.snap.settings.devices.keep_copies;
    widgets::field(ui, tr("Keep a copy of everything from my other devices here"), Some(tr(KEEP_ALL)), 48.0, |ui| {
        if widgets::toggle(ui, "devices-keep-copies", &mut on) {
            cx.ctl.patch_settings(serde_json::json!({ "devices": { "keep_copies": on } }));
        }
    });
    if !cx.snap.settings.devices.keep_copies {
        return;
    }
    let mirror = &pictures.mirror;
    ui.horizontal(|ui| {
        line(ui, &state_line(mirror.state, mirror.paused));
    });
    // Pause only while something runs or waits for a network; nothing to pause when it does not fit or is done.
    let can_pause = mirror.paused || matches!(mirror.state, MirrorState::Idle | MirrorState::Copying { .. } | MirrorState::Metered | MirrorState::Waiting { .. });
    if !can_pause {
        return;
    }
    let (label, glyph) = if mirror.paused { (tr("Resume"), icons::PLAY) } else { (tr("Pause"), icons::PAUSE) };
    if Button::new(label).icon(glyph).variant(Variant::Secondary).size(Size::Sm).id_salt("devices-keep-copies-pause").show(ui).clicked() {
        send(Action::Pictures(PictureAction::Pause(!mirror.paused)));
    }
}
