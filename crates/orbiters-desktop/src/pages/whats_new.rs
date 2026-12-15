//! What's new (batch 1216 [6]): a version's release notes in one dialog, in Markdown (`orbiters_ui::markdown`), in the
//! person's language else English. It opens by itself when the window is first shown on a new stable version
//! (`crate::release_notes::to_show`, after the first-use notices, never over another dialog), and from Settings > About.
//! One scroll area; its ×, Escape and a click beside it close it, and nothing opens after it.

use crate::backend::Ctl;
use crate::ipc::UpdateAction;
use crate::release_notes::Kept;
use egui::{vec2, Id, Rect};
use orbiters_i18n::{tr, tr_n};
use orbiters_ui::dialog::{Dialog, Part};
use orbiters_ui::markdown::{self, Look};
use orbiters_ui::theme::{self, weight, Txt};

fn request_id() -> Id {
    Id::unique("whats-new-request")
}

/// What Settings > About asks to open.
#[derive(Clone, Debug, Default)]
pub struct Request {
    /// What was pressed, for the dialog to grow out of.
    pub origin: Option<Rect>,
    /// These notes (a downloaded update's); none: this version's and those before it.
    pub notes: Option<Kept>,
}

/// Asks the window to open What's new.
pub fn request(ctx: &egui::Context, request: Request) {
    ctx.data_mut(|d| d.insert_temp(request_id(), request));
}

/// The request [`request`] left, once.
pub fn take_request(ctx: &egui::Context) -> Option<Request> {
    ctx.data_mut(|d| d.remove_temp::<Request>(request_id()))
}

/// Whether notes of `running` are kept on this computer (About's What's new row), looked at again every few seconds.
pub fn has_notes(ctx: &egui::Context, running: &str) -> bool {
    let id = Id::unique("whats-new-kept");
    let now = ctx.input(|i| i.time);
    if let Some((at, has)) = ctx.data(|d| d.get_temp::<(f64, bool)>(id)) {
        if now - at < 5.0 {
            return has;
        }
    }
    let has = !crate::release_notes::read().up_to(running).is_empty();
    ctx.data_mut(|d| d.insert_temp(id, (now, has)));
    has
}

/// A What's new dialog up.
pub struct WhatsNew {
    id: Id,
    origin: Rect,
    /// The notes shown, newest first.
    entries: Vec<Kept>,
    /// Opened by itself at the start: closing it marks the notes seen.
    at_start: bool,
}

impl WhatsNew {
    /// What's new of `entries` (newest first), growing out of `origin` (the page's middle when nothing was pressed).
    pub fn new(entries: Vec<Kept>, origin: Rect, at_start: bool) -> Option<Self> {
        if entries.is_empty() {
            return None;
        }
        static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Some(Self { id: Id::unique(("whats-new", n)), origin, entries, at_start })
    }

    /// The notes of the versions the service named for this start ([`crate::state::UpdateStatus::whats_new`]).
    pub fn at_start(versions: &[String], origin: Rect) -> Option<Self> {
        let store = crate::release_notes::read();
        let entries: Vec<Kept> = versions.iter().filter_map(|v| store.kept.iter().find(|k| k.version == *v).cloned()).collect();
        Self::new(entries, origin, true)
    }

    /// What [`Request`] asks: given notes (their date from those kept when they have none), else the notes of `running`
    /// and before.
    pub fn on_request(request: Request, running: &str, middle: Rect) -> Option<Self> {
        let store = crate::release_notes::read();
        let origin = request.origin.unwrap_or(middle);
        match request.notes {
            Some(mut kept) => {
                if kept.released.is_empty() {
                    kept.released = store.kept.iter().find(|k| k.version == kept.version).map(|k| k.released.clone()).unwrap_or_default();
                }
                Self::new(vec![kept], origin, false)
            }
            None => Self::new(store.up_to(running), origin, false),
        }
    }

    /// Shows it; false once it closed.
    pub fn show(&mut self, ctx: &egui::Context, ctl: &Ctl) -> bool {
        let newest = &self.entries[0];
        let title = tr!("What's new in {version}", version = newest.version);
        let date = crate::release_notes::date(&newest.released);
        let subtitle = if self.entries.len() > 1 {
            let more = tr_n("and {count} version before it", "and {count} versions before it", (self.entries.len() - 1) as u64);
            if date.is_empty() { more } else { format!("{date} · {more}") }
        } else {
            date
        };
        let mut clicked = None;
        let several = self.entries.len() > 1;
        let entries = &self.entries;
        let mut dialog = Dialog::new(self.id, self.origin, &title).width(680.0);
        if !subtitle.is_empty() {
            dialog = dialog.subtitle(&subtitle);
        }
        let response = dialog.show(ctx, |ui, part| {
            if part != Part::Body {
                return;
            }
            for (n, kept) in entries.iter().enumerate() {
                if several {
                    if n > 0 {
                        ui.add_space(14.0);
                        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), egui::Sense::hover());
                        ui.painter().hline(r.x_range(), r.center().y, theme::hairline());
                        ui.add_space(6.0);
                    }
                    // Each version under its own name and date.
                    let date = crate::release_notes::date(&kept.released);
                    let head = if date.is_empty() { kept.version.clone() } else { format!("{} · {date}", kept.version) };
                    let g = ui.painter().layout_job(Txt::new(head, 15.0).weight(weight::SEMIBOLD).color(theme::fg()).job(ui.available_width()));
                    let (r, _) = ui.allocate_exact_size(g.size(), egui::Sense::hover());
                    ui.painter().galley(r.min, g, theme::fg());
                }
                let shown = markdown::show(ui, kept.text(), &Look::body(), None);
                if shown.clicked.is_some() {
                    clicked = shown.clicked;
                }
            }
        });
        if let Some(url) = clicked {
            if let Err(e) = crate::controller::open_url(&url) {
                log_warn!("what's new: {e}", e = e);
            }
        }
        if response.closed {
            if self.at_start {
                ctl.updates(UpdateAction::NotesSeen);
            }
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_kept_opens_nothing() {
        assert!(WhatsNew::new(Vec::new(), Rect::ZERO, true).is_none());
        let kept = Kept { version: "0.3.14".into(), released: String::new(), notes: "- a".into() };
        assert!(WhatsNew::new(vec![kept], Rect::ZERO, false).is_some());
    }
}
