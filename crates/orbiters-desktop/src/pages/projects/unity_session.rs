//! A project already open in Unity: where "Open in Unity" was (the panel's hero card, its compact bar, the right-click
//! menus), Show (its window to the front, restored when minimised, or the dialog it waits on), Save & Exit (Unity asked
//! to quit as its close button does: it asks whether to save modified scenes, that question brought to the front, and
//! the panel says when it quit) and Kill (that project's editor ended after a confirmation; other editors untouched,
//! nothing deleted). The editors are looked at on a thread every second and a half while the page is shown
//! (`orbiters_projects::editor`, [`crate::pages::Watch`]): the page is drawn again only when a look differs from the
//! last, or while Unity is quitting.
use orbiters_i18n::tr;
use super::state::State;
use crate::pages::{Cx, Job};
use egui::{pos2, vec2, Align2, Rect, Ui};
use orbiters_projects::discovery::Project;
use orbiters_projects::editor::{self, Event, Session};
use orbiters_projects::starting::{self, Verdict, Waiting};
use orbiters_ui::theme::{self, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};
use orbiters_ui::{feedback, icons};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// One look at the editors: each project's (its process, whether it waits on a dialog), and what it is doing as it opens.
pub(super) type Looks = HashMap<PathBuf, (Option<(u32, bool)>, Verdict)>;

/// How often the editors are looked at.
const EVERY: Duration = Duration::from_millis(1500);
/// After Unity's save question was answered, how long it may take to quit before it counts as staying open (Cancel).
const QUITTING: Duration = Duration::from_secs(20);

impl State {
    /// The session of `project`'s editor.
    pub(super) fn session(&self, path: &std::path::Path) -> Session {
        self.sessions.get(path).map(|s| s.0).unwrap_or_default()
    }
    pub(super) fn poll_editors(&mut self, ctx: &egui::Context, cx: &mut Cx) {
        if let Some(r) = self.editor_action.take() {
            if let Err(e) = r {
                self.error = Some(e);
                self.close_by_hand();
                // What was asked did not happen: a look, now, says what Unity is doing.
                for s in self.sessions.values_mut() {
                    if let Session::Closing { pid, .. } | Session::Killing { pid } = s.0 {
                        s.0 = Session::Open { pid };
                    }
                }
                self.editors.stop();
            }
        }
        self.poll_stuck(ctx, cx);
        if self.fixture {
            return;
        }
        // Which projects the looks are for: another list is another watch.
        let listed = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            for p in &self.scan.projects {
                p.path.hash(&mut hasher);
            }
            hasher.finish()
        };
        let projects = &self.scan.projects;
        let new = self.editors.keep(ctx, &listed, EVERY, || {
            let projects: Vec<PathBuf> = projects.iter().map(|p| p.path.clone()).collect();
            move || {
                let editors = editor::running();
                let unread = editors.iter().any(|e| e.project.as_os_str().is_empty());
                // Still opening, or stuck there: followed look after look (`starting`).
                let verdicts: HashMap<PathBuf, Verdict> = starting::here().see_all(&starting::Here, &editors, &projects, Instant::now()).into_iter().collect();
                projects
                    .iter()
                    .map(|p| {
                        // The lock file is read only for an editor whose command line could not be.
                        let locked = unread && orbiters_projects::unity_open(p);
                        (p.clone(), (editor::of(&editors, p, locked).map(|e| (e.pid, e.asking)), verdicts.get(p).cloned().unwrap_or_default()))
                    })
                    .collect()
            }
        });
        // A look that differs is taken in at once. The same look says something more only while Unity quits after its
        // save question was answered: how long that takes decides whether it stayed open (`QUITTING`), so the last
        // look is taken in again at every period until then, on a frame asked for here.
        let again = new.is_none() && self.quitting() && self.editors_at.is_none_or(|t| t.elapsed() >= EVERY);
        if let Some(seen) = new.or_else(|| again.then(|| self.editors.seen()).flatten()) {
            self.editors_at = Some(Instant::now());
            self.apply_sessions(ctx, cx, seen);
        }
        // While Unity quits, and while there is a look to take in again: with none (the watch starting again, or given
        // up), a frame would have nothing to do, and the watch's own frame comes with its look.
        if self.quitting() && self.editors.seen().is_some() {
            ctx.request_repaint_after(EVERY);
        }
    }
    /// Whether an editor is quitting after its save question was answered: timed, so looked at whatever the looks see.
    fn quitting(&self) -> bool {
        self.sessions.values().any(|s| matches!(s.0, Session::Closing { answered: true, asking: false, .. }))
    }
    fn apply_sessions(&mut self, ctx: &egui::Context, cx: &mut Cx, seen: Looks) {
        let now = Instant::now();
        for (key, (seen, verdict)) in seen {
            if verdict == Verdict::Closed {
                self.verdicts.remove(&key);
            } else {
                self.verdicts.insert(key.clone(), verdict);
            }
            let (old, answered) = self.sessions.get(&key).copied().unwrap_or_default();
            let mut new = old.next(Event::Seen(seen));
            let project = self.scan.projects.iter().find(|p| p.path == key).cloned();
            let name = project.as_ref().map(|p| p.name.clone()).unwrap_or_default();
            // Unity asks whether to save: its question to the front.
            if let (Session::Closing { asking: false, .. }, Session::Closing { pid, asking: true, .. }) = (old, new) {
                if let Some(p) = &project {
                    let path = p.path.clone();
                    std::thread::spawn(move || editor::show(pid, &path));
                }
            }
            let mut at = None;
            if let Session::Closing { answered: true, asking: false, .. } = new {
                let since = *at.insert(answered.unwrap_or(now));
                if now.duration_since(since) > QUITTING {
                    new = new.next(Event::Stayed);
                    at = None;
                    cx.toasts.push(ctx, orbiters_ui::toast::Kind::Info, tr!("Unity kept {name} open", name = name));
                }
            }
            if old.ended(new) {
                let said = if matches!(old, Session::Killing { .. }) { tr!("Unity was ended: {name} can be opened again", name = name) } else { tr!("Unity saved and closed {name}", name = name) };
                cx.toasts.push(ctx, orbiters_ui::toast::Kind::Success, said);
                if self.kill_confirm.as_ref() == Some(&key) {
                    self.kill_confirm = None;
                }
            }
            if new == Session::Closed {
                self.sessions.remove(&key);
            } else {
                self.sessions.insert(key, (new, at));
            }
        }
    }
    fn editor_act(&mut self, ctx: &egui::Context, project: &Project, event: Event) {
        let key = project.path.clone();
        let Some((session, _)) = self.sessions.get(&key).copied() else { return };
        let Some(pid) = session.pid() else { return };
        let path = project.path.clone();
        if event != Event::Seen(None) {
            let next = session.next(event);
            self.sessions.insert(key, (next, None));
        }
        if self.fixture {
            return;
        }
        self.editor_action = Job::spawn(ctx, move || {
            match event {
                Event::Close => editor::close(pid, &path),
                Event::Kill => editor::kill(pid, &path),
                _ => editor::show(pid, &path),
            }
            .map_err(|e| format!("{e:#}"))
        });
    }
    /// What the editor of `path` is doing as it opens.
    pub(super) fn verdict(&self, path: &std::path::Path) -> Verdict {
        self.verdicts.get(path).cloned().unwrap_or_default()
    }

    /// What a package change or Open in Unity of `path` waits for, in this window.
    pub(super) fn waiting(&self, path: &std::path::Path) -> Option<Waiting> {
        if self.fixture {
            return self.fixture_waiting.filter(|_| self.selected.as_deref() == Some(path));
        }
        starting::here().waiting(path)
    }

    /// Ends what `path` waits for: the change is not made, or Unity not opened.
    pub(super) fn cancel_wait(&mut self, path: &std::path::Path) {
        if self.fixture {
            self.fixture_waiting = None;
            return;
        }
        starting::here().cancel(path);
    }

    /// The person's Close Unity and open again: closes `who`, the editor of `project` that looks stuck, if it still is that process
    /// and still silent (checked at that moment), and opens the project again.
    pub(super) fn reopen_stuck(&mut self, ctx: &egui::Context, project: &Project, who: starting::Identity) {
        if self.stuck_fix.running() || self.fixture {
            return;
        }
        let p = project.clone();
        self.stuck_fix = Job::spawn(ctx, move || (p.path.clone(), orbiters_projects::close_and_reopen(&p, &who).map(|_| ()).map_err(|e| format!("{e:#}"))));
    }

    /// Takes in Close Unity and open again when it ended.
    fn poll_stuck(&mut self, ctx: &egui::Context, cx: &mut Cx) {
        if let Some((path, done)) = self.stuck_fix.take() {
            match done {
                Ok(()) => cx.toasts.push(ctx, orbiters_ui::toast::Kind::Success, tr("Project sent to Unity")),
                Err(e) => self.not_opened(ctx, super::opening::Note::said(&path, e)),
            }
            self.editors.look_now();
        }
    }

    pub(super) fn show_editor(&mut self, ctx: &egui::Context, project: &Project) {
        self.editor_act(ctx, project, Event::Seen(None));
    }
    pub(super) fn save_and_exit(&mut self, ctx: &egui::Context, project: &Project) {
        self.editor_act(ctx, project, Event::Close);
    }
    pub(super) fn kill_editor(&mut self, ctx: &egui::Context, project: &Project) {
        self.kill_confirm = None;
        self.editor_act(ctx, project, Event::Kill);
    }
}

/// The controls of a project open in Unity, in `rect` (40 points high in the hero card, 32 in the compact bar): Show,
/// Save & Exit and Kill; Kill's confirmation; Unity closing or being ended. Nothing drawn (false) when it is not open.
pub(super) fn controls(ui: &mut Ui, state: &mut State, project: &Project, rect: Rect, salt: &str) -> bool {
    let ctx = ui.ctx().clone();
    let session = state.session(&project.path);
    if !session.open() {
        return false;
    }
    let small = rect.height() < 36.0;
    let size = if small { Size::Sm } else { Size::Md };
    let gap = 8.0;
    let confirming = state.kill_confirm.as_ref().is_some_and(|p| p == &project.path);
    let split = |weights: &[f32]| -> Vec<Rect> {
        let total: f32 = weights.iter().sum();
        let free = rect.width() - gap * (weights.len() - 1) as f32;
        let mut x = rect.left();
        weights
            .iter()
            .map(|w| {
                let r = Rect::from_min_size(pos2(x, rect.top()), vec2(free * w / total, rect.height()));
                x = r.right() + gap;
                r
            })
            .collect()
    };
    match session {
        Session::Killing { .. } => {
            let p = ui.painter();
            widgets::frame(p, rect, rect.height() * 0.5, theme::alpha(theme::DANGER, 0.12));
            feedback::spinner(p, pos2(rect.left() + 20.0, rect.center().y), 7.0, 2.0, theme::DANGER);
            widgets::text(p, pos2(rect.left() + 36.0, rect.center().y), Align2::LEFT_CENTER, &Txt::new(tr("Ending Unity…"), 12.5).color(theme::fg_2()));
        }
        _ if confirming => {
            // The longer words when they fit.
            let long = Button::new(tr("Kill, losing unsaved changes")).icon(icons::X_CIRCLE).size(size).desired_width(ui);
            let cancel_w = Button::new(tr("Cancel")).size(size).desired_width(ui);
            // Decided with the width the button then gets (Night PG2-11: the long words were chosen beside a Cancel of
            // its own width, then drawn in 63 % of the row, past both ends of the button in French): the row split
            // 1.7 : 1 as before when the words fit there; else the red button takes what Cancel leaves it.
            let short = Button::new(tr("Kill, losing changes")).icon(icons::X_CIRCLE).size(size).desired_width(ui);
            let r = split(&[1.7, 1.0]);
            let room = rect.width() - gap - cancel_w;
            let (words, need) = if long <= r[0].width() || long <= room { (tr("Kill, losing unsaved changes"), long) } else { (tr("Kill, losing changes"), short) };
            let r = if need <= r[0].width() {
                r
            } else {
                let kill = Rect::from_min_size(rect.min, vec2(room, rect.height()));
                vec![kill, Rect::from_min_max(pos2(kill.right() + gap, rect.top()), rect.max)]
            };
            let kill = Button::new(words)
                .icon(icons::X_CIRCLE)
                .variant(Variant::Danger)
                .size(size)
                .width(r[0].width())
                .id_salt((salt, "kill-confirm"));
            if widgets::pressed_fresh(&kill.show_at(ui, r[0]).on_hover_text(tr("Ends this project's Unity at once: what was not saved is lost. Other Unity windows stay."))) {
                state.kill_editor(&ctx, project);
            }
            if widgets::activated(&Button::new(tr("Cancel")).variant(Variant::Secondary).size(size).width(r[1].width()).id_salt((salt, "kill-cancel")).show_at(ui, r[1])) {
                state.kill_confirm = None;
            }
        }
        _ => {
            let (label, hint, enabled) = match session {
                Session::Closing { asking: true, .. } => (tr("Answer in Unity"), tr("Unity asks whether to save: answer it there (Show brings it to the front)"), true),
                Session::Closing { .. } => (tr("Closing…"), tr("Unity is saving and quitting"), false),
                _ => (tr("Save & Exit"), tr("Asks Unity to quit as its close button does: it offers to save modified scenes first"), true),
            };
            // Each button as wide as its words, what is left shared by Show and Save & Exit; Kill becomes its icon
            // alone when the words do not fit.
            let ws = Button::new(tr("Show")).icon(icons::ARROW_SQUARE_OUT).size(size).desired_width(ui);
            let wv = Button::new(label).icon(icons::FLOPPY_DISK).size(size).desired_width(ui);
            let wk = Button::new(tr("Kill")).icon(icons::X_CIRCLE).size(size).desired_width(ui);
            let icon_kill = ws + wv + wk + 2.0 * gap > rect.width();
            let kw = if icon_kill { rect.height() } else { wk };
            let extra = (rect.width() - ws - wv - kw - 2.0 * gap).max(0.0) * 0.5;
            let r0 = Rect::from_min_size(rect.min, vec2(ws + extra, rect.height()));
            let r1 = Rect::from_min_size(pos2(r0.right() + gap, rect.top()), vec2((rect.right() - kw - gap - r0.right() - gap).max(wv.min(rect.width() * 0.4)), rect.height()));
            let r2 = Rect::from_min_max(pos2(rect.right() - kw, rect.top()), rect.max);
            let r = [r0, r1, r2];
            state.anchors.insert(format!("{salt}-show"), r[0]);
            state.anchors.insert(format!("{salt}-kill"), r[2]);
            let show = Button::new(tr("Show")).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Primary).size(size).width(r[0].width()).id_salt((salt, "show"));
            if widgets::activated(&show.show_at(ui, r[0]).on_hover_text(tr("Brings this project's Unity window to the front"))) {
                state.show_editor(&ctx, project);
            }
            let save = Button::new(label).icon(icons::FLOPPY_DISK).variant(if matches!(session, Session::Closing { asking: true, .. }) { Variant::Warn } else { Variant::Secondary }).size(size).width(r[1].width()).enabled(enabled).id_salt((salt, "save"));
            if widgets::activated(&save.show_at(ui, r[1]).on_hover_text(hint)) {
                if matches!(session, Session::Closing { .. }) {
                    state.show_editor(&ctx, project);
                } else {
                    state.save_and_exit(&ctx, project);
                }
            }
            let kill_hint = tr("Ends this project's Unity without saving (asks first)");
            let pressed = if icon_kill {
                let b = widgets::IconButton::new(icons::X_CIRCLE, kill_hint).size(rect.height(), if small { 15.0 } else { 17.0 }).danger().backdrop(theme::control()).id_salt((salt, "kill"));
                widgets::activated(&b.show_at(ui, r[2]))
            } else {
                let b = Button::new(tr("Kill")).icon(icons::X_CIRCLE).variant(Variant::Ghost).size(size).width(r[2].width()).id_salt((salt, "kill"));
                widgets::activated(&b.show_at(ui, r[2]).on_hover_text(kill_hint))
            };
            if pressed {
                state.kill_confirm = Some(project.path.clone());
            }
        }
    }
    true
}

/// What the panel says, right under its hero, of a project whose Unity is stuck while opening it, or whose package change or Open
/// in Unity waits for the other: in plain words, with what the person can do. Nothing drawn (false) when there is nothing to say.
pub(super) fn opening_card(ui: &mut Ui, state: &mut State, project: &Project, salt: &str) -> bool {
    let ctx = ui.ctx().clone();
    #[derive(Clone, Copy, PartialEq)]
    enum Act {
        Reopen,
        Log,
        Cancel,
    }
    let verdict = state.verdict(&project.path);
    let fixing = state.stuck_fix.running();
    /// Its tint, icon, title, words and buttons.
    type Said = (egui::Color32, &'static str, String, String, Vec<(String, &'static str, Act)>);
    let (tint, icon, title, words, buttons): Said = match (state.waiting(&project.path), &verdict) {
        #[cfg(target_os = "macos")]
        (_, Verdict::PackageManager { .. }) => (
            theme::WARN,
            icons::WARNING,
            tr("Unity is waiting for its Package Manager").into(),
            tr("The Package Manager hasn’t connected. Check Unity’s log for the launch error.").into(),
            vec![(tr("Show Unity's log").into(), icons::FOLDER_OPEN, Act::Log)],
        ),
        (_, Verdict::Stuck { log, .. }) => {
            let mut buttons = vec![];
            if !fixing {
                buttons.push((tr("Close Unity and open again").to_string(), icons::ARROW_COUNTER_CLOCKWISE, Act::Reopen));
            }
            if log.is_some() {
                buttons.push((tr("Show Unity's log").to_string(), icons::FOLDER_OPEN, Act::Log));
            }
            let (title, words) = if fixing {
                (tr("Closing Unity and opening the project again…"), tr("Unity never showed its window, so nothing is lost."))
            } else {
                // Only said: a slow server can look the same, so nothing is closed until the person asks (REVIEW-2 F01).
                (
                    tr("Unity looks stuck while opening this project"),
                    tr("It has shown only its splash for minutes without working or writing to its log. It may still be waiting on something slow; if it stays so, close it and open the project again. It never opened the project, so nothing is lost."),
                )
            };
            (theme::WARN, icons::WARNING, title.to_string(), words.to_string(), buttons)
        }
        (Some(Waiting::ForUnity), _) => (
            theme::accent(),
            icons::CLOCK,
            tr("Waiting for Unity to finish opening this project").to_string(),
            tr("The package change runs by itself once Unity's window is up: packages changed while Unity loads them can leave it stuck.").to_string(),
            vec![(tr("Cancel").to_string(), icons::X, Act::Cancel)],
        ),
        (Some(Waiting::ForChange), _) => (
            theme::accent(),
            icons::CLOCK,
            tr("Waiting for the package change to end").to_string(),
            tr("Unity opens this project by itself once the change is over.").to_string(),
            vec![(tr("Cancel").to_string(), icons::X, Act::Cancel)],
        ),
        _ => return false,
    };
    let id = egui::Id::unique(("unity-opening-card", salt));
    let w = ui.available_width();
    let top_left = ui.cursor().min;
    let bg = ui.painter().add(egui::Shape::Noop);
    let inner = Rect::from_min_size(top_left + vec2(44.0, 12.0), vec2(w - 44.0 - 16.0, 100_000.0));
    let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)).id_salt(id));
    cu.spacing_mut().item_spacing = vec2(8.0, 6.0);
    let para = |ui: &mut Ui, txt: Txt| {
        let w = ui.available_width();
        let galley = ui.painter().layout_job(txt.job(w));
        let (r, _) = ui.allocate_exact_size(vec2(w, galley.size().y), egui::Sense::hover());
        ui.painter().galley(r.min, galley, theme::fg());
    };
    para(&mut cu, Txt::new(title, 13.5).weight(theme::weight::SEMIBOLD).line_height(19.0));
    para(&mut cu, Txt::new(words, 12.5).color(theme::fg_2()).line_height(18.0));
    let mut pressed = None;
    if !buttons.is_empty() {
        let widths: Vec<f32> = buttons.iter().map(|(l, g, _)| Button::new(l).icon(g).size(Size::Sm).desired_width(&cu)).collect();
        let (spots, h) = widgets::flow(&widths, cu.available_width(), 32.0, 8.0);
        let (r, _) = cu.allocate_exact_size(vec2(cu.available_width(), h), egui::Sense::hover());
        for (i, ((label, glyph, act), at)) in buttons.iter().zip(spots).enumerate() {
            let rect = Rect::from_min_size(r.min + at, vec2(widths[i], 32.0));
            let variant = if i == 0 && *act != Act::Cancel { Variant::Primary } else { Variant::Secondary };
            let name = match act {
                Act::Reopen => "reopen",
                Act::Log => "log",
                Act::Cancel => "cancel",
            };
            state.anchors.insert(format!("unity-opening-{salt}-{name}"), rect);
            if widgets::activated(&Button::new(label).icon(glyph).size(Size::Sm).variant(variant).id_salt((id, name)).show_at(&mut cu, rect)) {
                pressed = Some(*act);
            }
        }
    }
    let h = cu.min_rect().height() + 12.0 + 14.0;
    let rect = Rect::from_min_size(top_left, vec2(w, h));
    state.anchors.insert(format!("unity-opening-{salt}"), rect);
    let p = ui.painter();
    p.set(bg, egui::Shape::mesh(orbiters_ui::paint::squircle_mesh(rect, theme::squircle(14.0), theme::mix(theme::ink_900(), tint, 0.12), 1.0 / ctx.pixels_per_point())));
    let icon_at = pos2(rect.left() + 24.0, rect.top() + 21.5);
    if fixing || tint != theme::WARN {
        feedback::spinner(p, icon_at, 7.0, 2.0, tint);
    } else {
        widgets::icon(p, icon_at, icon, 16.0, tint);
    }
    ui.allocate_exact_size(vec2(w, h), egui::Sense::hover());
    ui.add_space(2.0);
    match pressed {
        Some(Act::Reopen) => {
            if let Verdict::Stuck { who, .. } = &verdict {
                state.reopen_stuck(&ctx, project, who.clone());
            }
        }
        Some(Act::Log) => {
            let log = match verdict {
                Verdict::Stuck { log, .. } => log,
                #[cfg(target_os = "macos")]
                Verdict::PackageManager { log } => Some(log),
                _ => None,
            };
            if let Some(log) = log.filter(|_| !state.fixture) {
                std::thread::spawn(move || orbiters_projects::reveal(&log));
            }
        }
        Some(Act::Cancel) => state.cancel_wait(&project.path),
        None => {}
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::Cx;
    use egui::{Event, PointerButton, RawInput, UiBuilder};
    use std::sync::Arc;

    struct Harness {
        ctx: egui::Context,
        state: State,
        toasts: orbiters_ui::toast::Toasts,
        ctl: crate::backend::Ctl,
        snap: crate::state::Snapshot,
        frame: u32,
    }

    impl Harness {
        fn new(scene: &str) -> Self {
            let ctx = egui::Context::default();
            orbiters_ui::install(&ctx);
            let mut state = State::default();
            state.fixture = true;
            state.stage(&ctx, scene);
            let snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
            let mut h = Self { ctx, state, toasts: Default::default(), ctl: Arc::new(crate::screenshot::Still), snap, frame: 0 };
            h.frames(40);
            h
        }

        fn run(&mut self, events: Vec<Event>) {
            self.frame += 1;
            let view = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 820.0));
            let input = RawInput { screen_rect: Some(view), time: Some(self.frame as f64 / 60.0), events, ..Default::default() };
            let (state, toasts, ctl, snap) = (&mut self.state, &mut self.toasts, &self.ctl, &self.snap);
            state.anchors.retain(|k, _| !k.starts_with("unity-opening-"));
            let mut output = self.ctx.run_ui(input, |ui| {
                let mut cx = Cx { ctl, snap, toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 40.0, go: None };
                let mut child = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(pos2(230.0, 60.0), view.max - vec2(20.0, 20.0))));
                super::super::show(&mut child, &mut cx, state);
            });
            output.textures_delta.clear();
        }

        fn frames(&mut self, n: u32) {
            for _ in 0..n {
                self.run(vec![]);
            }
        }

        fn at(&self, name: &str) -> Option<Rect> {
            self.state.anchors.get(&format!("unity-opening-panel{name}")).copied()
        }

        fn press(&mut self, name: &str) {
            let at = self.at(name).unwrap_or_else(|| panic!("no {name}: {:?}", self.state.anchors.keys().collect::<Vec<_>>())).center();
            self.run(vec![Event::PointerMoved(at)]);
            for pressed in [true, false] {
                self.run(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
            }
            self.frames(2);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_missing_package_manager_connection_only_offers_the_log() {
        let mut h = Harness::new("projects-detail");
        let project = h.state.scan.projects.first().cloned().unwrap();
        h.state.verdicts.insert(project.path.clone(), Verdict::PackageManager { log: "attempt.log".into() });
        h.frames(3);
        assert!(h.at("").unwrap().contains_rect(h.at("-log").unwrap()));
        assert!(h.at("-reopen").is_none());
    }

    /// 2026-12-01: Unity stuck on its splash, said where Open in Unity is, in sight, with its one fix and its log; a package change
    /// waiting for Unity to finish opening, said with Cancel, which ends the wait. The cards' menu has the fix too.
    #[test]
    fn a_stuck_editor_and_a_waiting_change_are_said_in_the_panel() {
        let view = Rect::from_min_max(pos2(230.0, 60.0), pos2(1260.0, 800.0));
        for (scene, buttons) in [("projects-unity-stuck", &["-reopen", "-log"][..]), ("projects-unity-waiting", &["-cancel"][..])] {
            let h = Harness::new(scene);
            let card = h.at("").unwrap_or_else(|| panic!("{scene}: no card"));
            assert!(view.contains_rect(card), "{scene}: {card:?}");
            for b in buttons {
                assert!(h.at(b).is_some_and(|r| card.contains_rect(r)), "{scene}: {b}");
            }
            let project = h.state.scan.projects.first().cloned().unwrap();
            let stuck = matches!(h.state.verdict(&project.path), Verdict::Stuck { .. });
            let menu = super::super::menus::project_items(&h.state, &project, true);
            assert_eq!(menu.iter().any(|(_, a)| *a == super::super::menus::ProjectAct::ReopenStuck), stuck, "{scene}");
        }
        let mut h = Harness::new("projects-unity-waiting");
        h.press("-cancel");
        assert_eq!(h.state.fixture_waiting, None);
        assert!(h.at("").is_none(), "the wait is over");
        // Nothing is said of an editor that opens as it should.
        let mut h = Harness::new("projects-detail");
        let path = h.state.scan.projects.first().unwrap().path.clone();
        h.state.verdicts.insert(path, Verdict::Opening { pid: 1, asking: false });
        h.frames(3);
        assert!(h.at("").is_none());
    }
}
