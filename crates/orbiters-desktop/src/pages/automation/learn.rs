//! "Press the pad or turn the knob you mean" (batch 1237): while a window shows it every MIDI device of this computer is heard, and the
//! first thing that moves is the one meant. The service stops by itself a few seconds after the window no longer asks.

use crate::osc_routes_view::{Command, Devices};
use crate::pages::Cx;
use egui::{pos2, vec2, Align2, Sense, Ui};
use orbiters_i18n::{tr, tr_n};
use orbiters_n4n0_core::routes::midi::Moved;
use orbiters_ui::anim;
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets;

/// How often the window says it still waits (seconds): the service gives up after three.
const STILL: f64 = 1.0;

#[derive(Default)]
pub struct Ear {
    /// When it was last said, by the interface's clock, and the last press known then: those before are not what was asked for.
    asked: Option<f64>,
    seen: Option<u64>,
}

impl Ear {
    /// The box that says what to do, and `chosen` once there is one. What moved since the last frame: its device and what it did.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx, chosen: Option<&str>) -> Option<(String, Moved)> {
        let ctx = ui.ctx().clone();
        let now = anim::time(&ctx);
        let known = cx.snap.osc_routes.devices.as_ref();
        let count = known.and_then(|d| d.moved.as_ref()).map_or(0, |m| m.2);
        if self.asked.is_none_or(|at| now < at || now - at >= STILL) {
            // Away for a while: what moved meanwhile was not for this.
            if self.asked.is_none_or(|at| now - at > 3.0 * STILL) {
                self.seen = Some(count);
            }
            self.asked = Some(now);
            cx.ctl.osc_routes(Command::Learn(true));
        }
        crate::pages::frame_in(&ctx, 0.25);
        draw(ui, known, chosen);
        let news = known.and_then(|d| d.moved.clone()).filter(|m| self.seen.is_some_and(|s| m.2 > s))?;
        self.seen = Some(news.2);
        Some((news.0, news.1))
    }
}

fn draw(ui: &mut Ui, known: Option<&Devices>, chosen: Option<&str>) {
    let ctx = ui.ctx().clone();
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::hover());
    let p = ui.painter().clone();
    let none = known.is_some_and(|d| d.ins.is_empty());
    widgets::frame(&p, r, 14.0, theme::ink_750());
    let c = pos2(r.left() + 32.0, r.center().y);
    if !none {
        // It listens: a ring that grows and fades, slowly.
        let t = if anim::is_live(&ctx) { (anim::time(&ctx) * 0.6).fract() as f32 } else { 0.35 };
        p.circle_stroke(c, 13.0 + 7.0 * t, egui::Stroke::new(1.5, theme::alpha(theme::accent(), 0.5 * (1.0 - t))));
    }
    p.circle_filled(c, 14.0, if none { theme::ink_700() } else { theme::alpha(theme::accent(), 0.16) });
    widgets::icon(&p, c, icons::DOTS_NINE, 15.0, if none { theme::fg_3() } else { theme::accent() });
    let (title, sub) = match (chosen, known) {
        (Some(chosen), _) => (chosen.to_string(), tr("Press another one to change it").to_string()),
        (None, Some(d)) if d.ins.is_empty() => (tr("No MIDI device is connected").to_string(), tr("Plug one in, then press one of its pads or turn a knob").to_string()),
        (None, d) => (tr("Press the pad or turn the knob you mean").to_string(), d.map(listens).unwrap_or_default()),
    };
    let (x, room) = (r.left() + 62.0, r.width() - 78.0);
    widgets::text_truncated(&p, pos2(x, r.center().y - 10.0), Align2::LEFT_CENTER, &Txt::new(title, 14.0).weight(weight::SEMIBOLD), room);
    widgets::text_truncated(&p, pos2(x, r.center().y + 11.0), Align2::LEFT_CENTER, &Txt::new(sub, 12.5).color(theme::fg_3()), room);
}

/// "Launchpad is connected", "3 devices are connected".
fn listens(d: &Devices) -> String {
    match d.ins.as_slice() {
        [one] => orbiters_i18n::tr!("{device} is connected", device = one),
        all => tr_n("{count} device is connected", "{count} devices are connected", all.len() as u64),
    }
}
