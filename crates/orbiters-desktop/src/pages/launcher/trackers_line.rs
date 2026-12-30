//! Under Play in VR while VRChat runs there: the body tracker one would want to know of (`crate::body_trackers`), and nothing when all is well.

use super::super::block;
use super::Cx;
use egui::{pos2, Ui};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, Txt};
use orbiters_ui::widgets;

/// Whether there is such a line. `under`: another one stands over it.
pub(super) fn show(ui: &mut Ui, cx: &mut Cx, index: usize, playing: bool, under: bool) -> bool {
    let Some(words) = cx.snap.trackers.play_line().filter(|_| playing) else { return false };
    if under {
        ui.add_space(8.0);
    }
    let room = (ui.available_width() - 46.0 - 14.0).max(80.0);
    let galley = ui.painter().layout_job(Txt::new(words, 13.0).color(theme::fg_2()).line_height(19.0).job(room));
    let height = (galley.size().y + 24.0).max(52.0);
    block(ui, cx, index, height, |ui, rect| {
        let p = ui.painter();
        widgets::frame(p, rect, 16.0, theme::surface_soft());
        widgets::icon(p, pos2(rect.left() + 26.0, rect.center().y), icons::WARNING_CIRCLE, 17.0, theme::WARN);
        p.galley(pos2(rect.left() + 46.0, rect.center().y - galley.size().y * 0.5), galley, theme::fg_2());
    });
    true
}
