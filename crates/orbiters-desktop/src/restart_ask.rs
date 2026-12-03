//! "Restart N4N0" from the close button's right-click menu or the tray (batch 1203 B): at once when nothing would be cut
//! short, otherwise a dialog says what would be interrupted and asks. The restart itself is the service's (`relaunch.rs`).

use crate::state::Snapshot;
use egui::{pos2, Id, Rect, Ui};
use orbiters_i18n::tr;
use orbiters_ui::dialog::{self, Dialog, Part};
use orbiters_ui::theme::{self, Txt};
use orbiters_ui::widgets::{self, Button, Variant};
use orbiters_ui::icons;
use std::sync::atomic::{AtomicU64, Ordering};

/// What a press of Restart does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Nothing runs that a restart would cut short.
    Now,
    /// It would interrupt this (`Snapshot::busy_with`'s words, English: shown through `tr`).
    Ask(&'static str),
}

/// What a restart would interrupt now: the same list as a restart to update waits for (a recording made or saved, a
/// reconstruction, a call, an upload, the speech models' download, a clean-up).
pub fn decide(snap: &Snapshot) -> Decision {
    snap.busy_with().map_or(Decision::Now, Decision::Ask)
}

static ASKED: AtomicU64 = AtomicU64::new(0);

/// The open question.
pub struct Ask {
    id: Id,
    origin: Rect,
    work: &'static str,
    went: bool,
}

impl Ask {
    pub fn new(work: &'static str, origin: Rect) -> Self {
        Self { id: Id::unique(("restart-ask", ASKED.fetch_add(1, Ordering::Relaxed))), origin, work, went: false }
    }

    /// Draws it. `(still up, restart now)`: the second is true once, at the press of Restart anyway.
    pub fn show(&mut self, ctx: &egui::Context) -> (bool, bool) {
        let work = tr(self.work);
        let mut go = false;
        let id = self.id;
        let response = Dialog::new(id, self.origin, tr("Restart N4N0?"))
            .glyph(icons::ARROW_CLOCKWISE)
            .subtitle(tr("The window, the tray service and the overlay close and start again"))
            .width(460.0)
            .footer(true)
            .show(ctx, |ui, part| match part {
                Part::Body => body(ui, work),
                Part::Footer => go |= footer(ui, ctx, id),
            });
        let now = go && !self.went;
        if now {
            self.went = true;
            dialog::close(ctx, id);
        }
        (!response.closed, now)
    }
}

fn body(ui: &mut Ui, work: &str) {
    let w = ui.available_width();
    let line = orbiters_i18n::tr!("Restarting now interrupts {work}.", work = work);
    let job = ui.painter().layout_job(Txt::new(&line, 13.0).color(theme::fg()).line_height(19.0).job(w - 28.0));
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, job.size().y + 10.0), egui::Sense::hover());
    widgets::icon(ui.painter(), pos2(r.left() + 8.0, r.top() + 9.5), icons::WARNING, 15.0, theme::WARN);
    ui.painter().galley(pos2(r.left() + 28.0, r.top()), job, theme::fg());
    let note = ui.painter().layout_job(Txt::new(tr("Wait until it ends to lose nothing: N4N0 then restarts on the same page."), 12.0).color(theme::fg_3()).line_height(18.0).job(w));
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, note.size().y + 6.0), egui::Sense::hover());
    ui.painter().galley(pos2(r.left(), r.top() + 6.0), note, theme::fg_3());
}

/// Right to left: true when Restart anyway was pressed.
fn footer(ui: &mut Ui, ctx: &egui::Context, id: Id) -> bool {
    let go = widgets::activated(&Button::new(tr("Restart anyway")).icon(icons::ARROW_CLOCKWISE).variant(Variant::Warn).id_salt("restart-go").show(ui));
    if widgets::activated(&Button::new(tr("Cancel")).variant(Variant::Ghost).id_salt("restart-cancel").show(ui)) {
        dialog::close(ctx, id);
    }
    go
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::CaptureState;

    /// Nothing running: at once. A recording (or one being saved), a reconstruction, a call: asked first, naming it.
    #[test]
    fn a_restart_asks_only_when_it_would_interrupt_something() {
        let mut s = Snapshot::new(orbiters_core::settings::Settings::default());
        assert_eq!(decide(&s), Decision::Now);
        s.capture.state = CaptureState::Recording;
        assert_eq!(decide(&s), Decision::Ask("the recording"));
        s.capture.state = CaptureState::Stopping;
        assert_eq!(decide(&s), Decision::Ask("the recording"), "still being saved");
        s.capture.state = CaptureState::Idle;
        s.reconstruct_queue.push(std::path::PathBuf::from("session"));
        assert_eq!(decide(&s), Decision::Ask("the reconstruction"));
        s.reconstruct_queue.clear();
        s.n4n0.voice.downloading = Some(0.5);
        assert_eq!(decide(&s), Decision::Ask("the speech models' download"));
    }
}
