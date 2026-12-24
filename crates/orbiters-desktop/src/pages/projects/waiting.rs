//! What was pressed while something else ran (batch 1236, the owner: Add Mixer, then Update all, and one of the two was
//! lost). Package work goes one at a time: a press meanwhile waits its turn, says what it waits for, and a second press
//! takes it back. Its plan is made when it starts, on the project as it is then, never from what the page showed at the
//! press. What could not be done stays said (which package, why) with one press to go on, until done or put away.
use super::state::{Modal, Outcome, State, MIXER};
use egui::{pos2, vec2, Rect, Sense, Shape, Ui, UiBuilder};
use orbiters_core::account::Server;
use orbiters_i18n::tr;
use orbiters_projects::avatars::Avatar;
use orbiters_projects::discovery::Project;
use orbiters_projects::{updates, vpm};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, Size, Variant};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// Package work of the page.
#[derive(Clone, Debug)]
pub(super) enum Work {
    /// Mixer into the project.
    Mixer(Project),
    /// Update all, in each project (its folder, its name).
    Updates(Vec<(PathBuf, String)>),
    /// N4N0 (or My Avatar only) on an avatar, gone on with once what stood in its way changed.
    Add { project: Project, avatar: Avatar, nano: bool, server: Server },
    /// One package to a version, its plan shown first when others have to change with it.
    Package { path: PathBuf, name: String, display: String, version: String },
}

impl Work {
    fn same(&self, other: &Work) -> bool {
        match (self, other) {
            (Work::Mixer(a), Work::Mixer(b)) => a.path == b.path,
            (Work::Updates(a), Work::Updates(b)) => a.iter().map(|p| &p.0).eq(b.iter().map(|p| &p.0)),
            (Work::Add { project: a, avatar: x, .. }, Work::Add { project: b, avatar: y, .. }) => a.path == b.path && x.id == y.id,
            (Work::Package { path: a, name: x, .. }, Work::Package { path: b, name: y, .. }) => a == b && x == y,
            _ => false,
        }
    }
    fn updates(&self, path: &Path) -> bool {
        matches!(self, Work::Updates(list) if list.iter().any(|(p, _)| p == path))
    }
}

/// Something that was not done: said until it is, or until it is put away.
#[derive(Clone, Debug)]
pub(super) struct Undone {
    pub path: PathBuf,
    pub title: String,
    pub why: String,
    /// The button that goes on, and what it does.
    pub act: String,
    pub work: Work,
    /// Left as it was on purpose (another package holds it), rather than failed.
    pub held: bool,
}

#[derive(Default)]
pub(super) struct Line {
    queue: VecDeque<Work>,
    /// What runs now, when it came through here.
    pub now: Option<Work>,
    /// Mixer goes in after the updates that were in its way: once, never round and round.
    mixer_again: bool,
    /// What goes on once the plan the person applies is in.
    pub then: Option<Work>,
    pub undone: Vec<Undone>,
}

impl Line {
    /// Screenshots: `work` shown waiting.
    pub fn wait_for_screenshots(&mut self, work: Work) {
        self.queue.push_back(work);
    }
}

impl State {
    /// What runs, in words, without its dots.
    pub(super) fn doing(&self) -> String {
        let said = match self.acting() {
            Some(label) if !label.is_empty() => label.to_string(),
            _ => tr("Updating packages…").to_string(),
        };
        said.trim_end_matches('…').to_string()
    }

    pub(super) fn mixer_waits(&self, path: &Path) -> bool {
        self.line.queue.iter().any(|w| matches!(w, Work::Mixer(p) if p.path == path))
    }

    /// Update all of `path` (or, none, of several projects at once) waits its turn.
    pub(super) fn updates_wait(&self, path: Option<&Path>) -> bool {
        self.line.queue.iter().any(|w| match path {
            Some(path) => w.updates(path),
            None => matches!(w, Work::Updates(_)),
        })
    }

    /// Does `work` now, or in its turn when something runs. Pressed again while it waits, it is taken back.
    pub(super) fn ask_work(&mut self, ctx: &egui::Context, work: Work) {
        if let Some(i) = self.line.queue.iter().position(|w| w.same(&work)) {
            self.line.queue.remove(i);
        } else if !self.running() && self.line.queue.is_empty() {
            self.start_work(ctx, work);
        } else if !self.line.now.as_ref().is_some_and(|w| w.same(&work)) {
            self.line.queue.push_back(work);
        }
        ctx.request_repaint();
    }

    /// Takes Update all back, for `path` or whichever waits.
    pub(super) fn updates_back(&mut self, path: Option<&Path>) {
        self.line.queue.retain(|w| match path {
            Some(path) => !w.updates(path),
            None => !matches!(w, Work::Updates(_)),
        });
    }

    fn start_work(&mut self, ctx: &egui::Context, work: Work) {
        self.line.undone.retain(|u| !u.work.same(&work));
        self.line.now = Some(work.clone());
        self.plan_open = false;
        match work {
            Work::Mixer(project) => self.start_mixer(ctx, &project),
            Work::Updates(targets) => self.run_update_all(ctx, targets),
            Work::Add { project, avatar, nano, server } => self.install(ctx, project, avatar, nano, server, Rect::NOTHING),
            Work::Package { path, name, display, version } => {
                let label = tr!("Updating {package} to {version}…", package = display, version = version);
                let change = vpm::Change::Install { names: vec![(name.clone(), Some(version))], prerelease: self.prerelease };
                super::panel::change_action(self, ctx, path, change, &label, &name);
            }
        }
    }

    /// Starts what waits, once nothing runs. A question on screen (a plan to accept) is answered first.
    pub(super) fn go_on(&mut self, ctx: &egui::Context) {
        if self.running() || matches!(self.modal, Some(Modal::Conflict)) {
            return;
        }
        if let Some(work) = self.line.queue.pop_front() {
            self.start_work(ctx, work);
            ctx.request_repaint();
        }
    }

    /// The page's action ended well: `then` goes on, and what the page knew of the project's packages is of before.
    pub(super) fn work_done(&mut self, packages: bool) {
        let now = self.line.now.take();
        if let Some(Work::Mixer(project)) = &now {
            self.line.mixer_again = false;
            // In: its card folds at once, not when the packages were read again (it offered Mixer a second time meanwhile).
            if self.selected.as_ref() == Some(&project.path) {
                if let Some(p) = self.view.packages.iter_mut().find(|p| p.name == MIXER && p.installed.is_none()) {
                    p.installed = p.versions.first().cloned();
                }
            }
        }
        if packages {
            self.updates_old();
        }
        if let Some(work) = self.line.then.take() {
            self.line.queue.push_front(work);
        }
    }

    /// The updates known are those of the packages before the change just made: none is offered from them.
    pub(super) fn updates_old(&mut self) {
        if !self.fixture {
            self.updates = None;
            self.updates_job = Default::default();
        }
        self.plan_open = false;
        self.refresh_updates.invalidate();
    }

    /// Whether a conflict just met is left to the updates waiting for the same project: Mixer needs a newer Toolkit than the
    /// other tools take, and Update all brings them all along. Mixer then goes in after it, once.
    pub(super) fn after_the_updates(&mut self, path: &Path) -> bool {
        let Some(Work::Mixer(project)) = self.line.now.clone().filter(|_| !self.line.mixer_again) else { return false };
        if project.path != path || !self.line.queue.iter().any(|w| w.updates(path)) {
            return false;
        }
        self.line.mixer_again = true;
        self.line.now = None;
        self.line.queue.push_back(Work::Mixer(project));
        true
    }

    /// The page's action ended without doing what was asked. True when it is said here, with its way on.
    pub(super) fn work_failed(&mut self, why: &str) -> bool {
        self.line.then = None;
        match self.line.now.take() {
            Some(Work::Mixer(project)) => {
                self.line.mixer_again = false;
                self.say_undone(Undone {
                    path: project.path.clone(),
                    title: tr("Mixer was not added").into(),
                    why: why.into(),
                    act: tr("Try again").into(),
                    work: Work::Mixer(project),
                    held: false,
                });
                true
            }
            _ => false,
        }
    }

    pub(super) fn say_undone(&mut self, undone: Undone) {
        self.line.undone.retain(|u| !(u.work.same(&undone.work)));
        self.line.undone.push(undone);
    }

    /// Update all ended: what it could not do, project by project.
    pub(super) fn updates_ended(&mut self, summary: &updates::BatchSummary) {
        self.line.now = None;
        for f in &summary.failed {
            self.say_undone(Undone {
                path: f.path.clone(),
                title: tr!("{name}: not everything was updated", name = f.name),
                why: f.why.clone(),
                act: tr("Try again").into(),
                work: Work::Updates(vec![(f.path.clone(), f.name.clone())]),
                held: false,
            });
        }
        // One project: what stays behind, and why (the rows of its panel say the same, each with its plan).
        if let [left] = &summary.left[..] {
            if let Some(first) = left.held.first() {
                let lines: Vec<String> = left.held.iter().map(|h| tr!("{package} {version}: {why}", package = h.display_name, version = h.version, why = h.why)).collect();
                self.say_undone(Undone {
                    path: left.path.clone(),
                    title: tr("Everything that can go together is up to date").into(),
                    why: lines.join("\n"),
                    act: tr!("See what {package} needs", package = first.display_name),
                    work: Work::Package { path: left.path.clone(), name: first.name.clone(), display: first.display_name.clone(), version: first.version.clone() },
                    held: true,
                });
            }
        }
    }
}

fn para(ui: &mut Ui, txt: Txt) {
    let w = ui.available_width();
    let galley = ui.painter().layout_job(txt.job(w));
    let (r, _) = ui.allocate_exact_size(vec2(w, galley.size().y), Sense::hover());
    ui.painter().galley(r.min, galley, theme::fg());
}

/// What was not done, each with its way on: in the panel, its project's; in the gallery (`path` none), every project's.
pub(super) fn undone(ui: &mut Ui, state: &mut State, path: Option<&Path>) {
    let ctx = ui.ctx().clone();
    let shown: Vec<(usize, Undone)> = state.line.undone.iter().cloned().enumerate().filter(|(_, u)| path.is_none_or(|p| p == u.path)).collect();
    let (mut away, mut go) = (None, None);
    for (i, u) in shown {
        let tone = if u.held { theme::WARN } else { theme::DANGER };
        let w = ui.available_width();
        let top = ui.cursor().min;
        let bg = ui.painter().add(Shape::Noop);
        let inner = Rect::from_min_size(top + vec2(44.0, 12.0), vec2(w - 88.0, 100_000.0));
        let mut cu = ui.new_child(UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)).id_salt(("undone", i)));
        cu.spacing_mut().item_spacing = vec2(8.0, 6.0);
        para(&mut cu, Txt::new(&u.title, 13.0).weight(weight::SEMIBOLD).line_height(19.0));
        para(&mut cu, Txt::new(&u.why, 12.0).color(theme::fg_2()).line_height(17.0));
        cu.add_space(2.0);
        let icon = if u.held { icons::INFO } else { icons::ARROW_COUNTER_CLOCKWISE };
        let b = Button::new(&u.act).icon(icon).variant(if u.held { Variant::Secondary } else { Variant::Primary }).size(Size::Sm).id_salt(("undone-go", i));
        let resp = b.show(&mut cu);
        state.anchors.insert(format!("undone-{i}"), resp.rect);
        if widgets::activated(&resp) {
            state.anchors.insert("conflict-origin".into(), resp.rect);
            go = Some((i, u.work.clone()));
        }
        let h = cu.min_rect().height() + 26.0;
        let rect = Rect::from_min_size(top, vec2(w, h));
        let p = ui.painter();
        p.set(bg, Shape::rect_filled(rect, theme::radius(14.0), theme::alpha(tone, 0.1)));
        widgets::icon(p, pos2(rect.left() + 24.0, rect.top() + 21.5), icons::WARNING, 16.0, tone);
        let x = Rect::from_center_size(pos2(rect.right() - 22.0, rect.top() + 21.5), vec2(28.0, 28.0));
        if widgets::activated(&IconButton::new(icons::X, orbiters_i18n::mark("Close")).size(28.0, 13.0).id_salt(("undone-x", i)).show_at(ui, x)) {
            away = Some(i);
        }
        ui.allocate_exact_size(vec2(w, h), Sense::hover());
        ui.add_space(12.0);
    }
    if let Some((i, work)) = go {
        state.line.undone.remove(i);
        state.ask_work(&ctx, work);
    } else if let Some(i) = away {
        state.line.undone.remove(i);
    }
}

/// The line under a button whose work waits: what it waits for.
pub(super) fn waits_line(ui: &mut Ui, state: &State, words: &str) {
    let w = ui.available_width();
    let galley = ui.painter().layout_job(Txt::new(words.replace("{what}", &state.doing()), 12.0).color(theme::fg_2()).line_height(17.0).job(w - 24.0));
    let (r, _) = ui.allocate_exact_size(vec2(w, galley.size().y + 6.0), Sense::hover());
    widgets::icon(ui.painter(), pos2(r.left() + 8.0, r.top() + 10.0), icons::CLOCK, 13.0, theme::accent());
    ui.painter().galley(pos2(r.left() + 22.0, r.top() + 2.0), galley, theme::fg_2());
}

/// Adds Mixer from the Orbiters repository, or says what has to change with it.
pub(super) fn mixer(path: PathBuf) -> anyhow::Result<Outcome> {
    match orbiters_projects::runtime()?.block_on(vpm::install_orbiters(&orbiters_projects::vcc_dir(), &path, &[MIXER])) {
        Ok(()) => Ok(Outcome::Changed(tr("Mixer is in the project: open it in Unity to try it").into())),
        Err(e) => Ok(Outcome::Conflict(path, e.downcast::<orbiters_projects::coherent::Conflicted>()?.plan)),
    }
}
