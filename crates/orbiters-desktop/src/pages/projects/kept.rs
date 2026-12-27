//! "Keep up to date" (batch 1235, `orbiters_projects::keep`): the switch for every project beside the gallery's Update all, the one
//! of a project at the head of its Packages card, and what was last done there by itself. The switches are saved at once; the tray
//! service does the updates (`controller::kept_projects`), and the page reads its journal again when it changed.
use super::state::State;
use crate::pages::{ago, frame_in, Job};
use egui::{pos2, vec2, Rect, Ui};
use orbiters_core::app_log::OrLog as _;
use orbiters_i18n::{mark, tr};
use orbiters_projects::{discovery, keep};
use orbiters_ui::{icons, widgets};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The journal's date is looked at this often while the page shows.
const LOOK: Duration = Duration::from_secs(5);

pub(super) const KEEP: &str = mark("Keep up to date");
pub(super) const KEEP_ABOUT: &str = mark("Package updates install by themselves while the project is closed in Unity. A new major version and the VRChat SDK are left to you.");
const KEEP_ALL_ABOUT: &str = mark("Every project's package updates install by themselves while it is closed in Unity. New major versions and the VRChat SDK are left to you. Each project has its own switch too, in its Packages.");
const KEEP_ALL_ON: &str = mark("On for every project. Press to turn it off everywhere.");

#[derive(Default)]
pub(super) struct Kept {
    pub choices: keep::Choices,
    pub done: keep::Journal,
    /// The files' dates when they were read, and when they were last looked at.
    read: Option<(u64, u64)>,
    looked: Option<Instant>,
    job: Job<(keep::Choices, keep::Journal, u64)>,
    /// Changes made here, and how many of them are saved: a list read before one would undo it.
    changes: u64,
    saved: Arc<AtomicU64>,
}

impl State {
    pub(super) fn poll_kept(&mut self, ctx: &egui::Context) {
        if self.fixture {
            return;
        }
        if let Some((choices, done, saved)) = self.kept.job.take() {
            if saved == self.kept.changes {
                self.kept.choices = choices;
            }
            let before = std::mem::replace(&mut self.kept.done, done);
            // Something was updated while the page showed: its cards and packages as they are now.
            if self.kept.read.is_some_and(|(_, journal)| journal != 0) && before.projects != self.kept.done.projects {
                self.refresh_updates.invalidate();
                self.load_view(ctx, false);
                self.refresh(ctx, false);
            }
        }
        if !orbiters_ui::anim::is_live(ctx) || self.kept.job.running() {
            return;
        }
        if let Some(left) = self.kept.looked.map(|t| LOOK.saturating_sub(t.elapsed())).filter(|t| !t.is_zero()) {
            if self.kept.choices.any() {
                frame_in(ctx, left.as_secs_f64());
            }
            return;
        }
        self.kept.looked = Some(Instant::now());
        if self.kept.choices.any() {
            frame_in(ctx, LOOK.as_secs_f64());
        }
        let now = (discovery::fingerprint(&keep::choices_file()), discovery::fingerprint(&keep::journal_file()));
        if self.kept.read.replace(now) != Some(now) {
            let saved = self.kept.saved.clone();
            self.kept.job = Job::spawn(ctx, move || {
                let saved = saved.load(Ordering::SeqCst);
                (keep::choices(), keep::journal(), saved)
            });
        }
    }

    pub(super) fn keeps(&self, path: &Path) -> bool {
        self.kept.choices.keeps(path, !self.is_hidden(path))
    }

    /// Turns a switch, here at once and saved on a worker.
    pub(super) fn keep(&mut self, edit: impl Fn(&mut keep::Choices) + Send + 'static) {
        edit(&mut self.kept.choices);
        if self.fixture {
            return;
        }
        self.kept.changes += 1;
        let saved = self.kept.saved.clone();
        let working = crate::pages::Working::begin();
        std::thread::Builder::new()
            .name("kept-projects".into()) // i18n: not shown (thread name)
            .spawn(move || {
                let _working = working;
                match keep::change(edit) {
                    Ok(()) => drop(saved.fetch_add(1, Ordering::SeqCst)),
                    Err(e) => orbiters_core::log_warn!("kept projects: {e:#}", e = e), // i18n: not shown (the log)
                }
            })
            .or_log("a thread could not be started"); // i18n: not shown (the log)
    }
}

/// The gallery's switch for every project, at the left of `right` on the row of the projects' title; the room it took. Its words go
/// before anything else does where the row is narrow.
pub(super) fn all_chip(ui: &mut Ui, state: &mut State, row: Rect, right: f32, room: f32) -> f32 {
    let on = state.kept.choices.all;
    let words = tr(KEEP);
    let make = |label: &'static str| widgets::Chip::new(label).control().icon(icons::ARROW_CLOCKWISE).selected(on).id_salt("projects-keep-all");
    let full = make(words).width(ui);
    let chip = if full <= room { make(words) } else { make("") };
    let w = chip.width(ui);
    let r = Rect::from_min_size(pos2(right - w, row.top() + 16.0 - widgets::CHIP_H * 0.5), vec2(w, widgets::CHIP_H));
    state.anchors.insert("projects-keep-all".into(), r);
    let out = chip.show_at(ui, r);
    let pressed = out.pressed;
    let _ = out.response.on_hover_text(if on { tr(KEEP_ALL_ON) } else { tr(KEEP_ALL_ABOUT) });
    if pressed {
        state.keep(move |c| c.set_all(!on));
    }
    w
}

/// The project's own switch, with what was last done by itself under it.
pub(super) fn row(ui: &mut Ui, state: &mut State, path: &Path) {
    let mut on = state.keeps(path);
    let mut about = tr(KEEP_ABOUT).to_string();
    if let Some(done) = state.kept.done.of(path) {
        let when = ago(ui.ctx(), done.at, if state.fixture { done.at + 240 } else { discovery::now() });
        let moved = crate::controller::kept_projects::moved(done);
        about.push('\n');
        about.push_str(&match done.why() {
            None => tr!("Updated {when}: {packages}", when = when, packages = moved),
            Some(why) => tr!("Not updated {when} ({packages}): {why}", when = when, packages = moved, why = why),
        });
    }
    let path = path.to_path_buf();
    let mut turned = false;
    widgets::field(ui, tr(KEEP), Some(&about), 48.0, |ui| {
        state.anchors.insert("project-keep".into(), Rect::from_min_size(pos2(ui.max_rect().right() - 48.0, ui.max_rect().center().y - 14.0), vec2(48.0, 28.0)));
        turned = widgets::toggle(ui, "keep-up-to-date", &mut on);
    });
    if turned {
        state.keep(move |c| c.set(&path, on));
    }
}
