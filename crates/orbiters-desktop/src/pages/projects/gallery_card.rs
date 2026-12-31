//! Project cards and the panel share the same offers. Package-only updates lead to
//! Packages. Avatar assets go through My Avatar, leaving the SDK upload to the user.
use super::art;
use super::state::{server, Modal, Outcome, State};
use crate::pages::{Cx, Job};
use egui::{pos2, vec2, Rect, Sense, Ui};
use orbiters_i18n::tr;
use orbiters_projects::avatars::Avatar;
use orbiters_projects::discovery::Project;
use orbiters_projects::gallery_updates::{self, Update};
use orbiters_projects::{setup, vpm};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};
use orbiters_ui::icons;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::refresh_updates::EVERY;
/// How often the shown project's avatars are looked at again for N4N0 (two small local files).
const N4N0_EVERY: Duration = Duration::from_secs(10);

/// Update & upload of one asset: its name, the version the avatar carries, the one it gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ItemUpdate {
    /// The asset's id on the gallery: what a retry looks for again (two assets may share a name, REVIEW-2 F04).
    pub asset_id: u64,
    pub name: String,
    pub from: String,
    pub to: String,
}

/// What the gallery offers a project's avatars: the updates, and whether the project's My Avatar updates in place.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Look {
    pub path: PathBuf,
    pub updates: Vec<Update>,
    pub in_place: bool,
}

impl State {
    pub(super) fn poll_listings(&mut self, ctx: &egui::Context, cx: &mut Cx) {
        if self.fixture || !self.started {
            return;
        }
        if self.refresh_updates.visiting(cx.visit) && self.ours_checked.is_some_and(|t| t.elapsed() >= Duration::from_secs(3)) {
            self.ours_checked = None;
        }
        let told = cx.snap.listings_changed;
        if self.listings_seen.replace(told).is_some_and(|seen| seen != told) {
            // Remember a push even if a request is already in flight.
            self.ours_checked = None;
            self.refresh_updates.invalidate();
        }
        if self.ours_job.take() == Some(Ok(true)) {
            self.refresh_updates.listings_changed();
            self.load_view(ctx, false);
            self.view_quiet = true;
        }
        let live = orbiters_ui::anim::is_live(ctx);
        if live && !self.ours_job.running() && self.ours_checked.is_none_or(|t| t.elapsed() >= EVERY) {
            self.ours_checked = Some(Instant::now());
            self.ours_job = Job::spawn(ctx, || {
                orbiters_projects::runtime().and_then(|rt| rt.block_on(vpm::refresh_orbiters(&orbiters_projects::vcc_dir()))).map_err(|e| format!("{e:#}"))
            });
        }
        if live {
            if let Some(checked) = self.ours_checked {
                crate::pages::frame_in(ctx, EVERY.saturating_sub(checked.elapsed()).as_secs_f64());
            }
        }
        self.refresh_updates.poll(ctx, &self.scan.projects, server(cx), cx.visit, self.prerelease, &mut self.asset_looks);
        let Some(path) = self.selected.clone() else { return };
        // Which avatars carry N4N0: local files only (My Avatar's ledger, the avatar manifests), read again often, as Unity may
        // change them at any time.
        if let Some((p, on)) = self.n4n0_job.take() {
            self.n4n0_on = Some((p, on));
        }
        let n4n0_due = self.n4n0_checked.as_ref().is_none_or(|(p, at)| *p != path || at.elapsed() >= N4N0_EVERY);
        if live && n4n0_due && !self.n4n0_job.running() {
            if let Some(project) = self.scan.projects.iter().find(|p| p.path == path) {
                self.n4n0_checked = Some((path.clone(), Instant::now()));
                let avatars: Vec<(String, String)> = project.avatars.iter().map(|a| (a.id.clone(), a.name.clone())).collect();
                let at = path.clone();
                self.n4n0_job = Job::spawn(ctx, move || {
                    use orbiters_core::account::Server;
                    let ids: Vec<u64> = [Server::Development, Server::Production].into_iter().filter_map(Server::n4n0_gallery_asset_id).collect();
                    (at.clone(), gallery_updates::n4n0_on(&orbiters_core::paths::avatars_dir(), &at, &avatars, &ids))
                });
            }
        }
    }

    /// Check now: every repository asked again, and the gallery.
    pub(super) fn check_now(&mut self, ctx: &egui::Context) {
        self.repos_checked = Some(Instant::now());
        self.ours_checked = Some(Instant::now());
        self.refresh_updates.invalidate();
        self.load_view(ctx, true);
    }

    /// Whether the avatar `id` of the project at `path` carries N4N0, as last looked (screenshot scenes: what they set, else none).
    pub(super) fn n4n0_of(&self, path: &std::path::Path, id: &str) -> gallery_updates::N4n0On {
        match self.n4n0_on.as_ref().filter(|(p, _)| p == path).and_then(|(_, on)| on.get(id)) {
            Some(on) => on.clone(),
            None if self.fixture => gallery_updates::N4n0On::No,
            None => gallery_updates::N4n0On::Unknown,
        }
    }

    /// The gallery's newer N4N0 for the avatar `id` of the project at `path`, when there is one.
    pub(super) fn n4n0_update_of(&self, path: &std::path::Path, id: &str) -> Option<Update> {
        use orbiters_core::account::Server;
        let ids: Vec<u64> = [Server::Development, Server::Production].into_iter().filter_map(Server::n4n0_gallery_asset_id).collect();
        self.gallery_of(path)?.updates.iter().find(|u| u.carried.avatar_id == id && ids.contains(&u.carried.asset_id)).cloned()
    }

    /// An Update & upload of another project than `path` is under way (being prepared, or followed in Unity): this one waits
    /// for it, so that the other is never forgotten while Unity still works on it (ST11).
    pub(super) fn update_elsewhere(&self, path: &std::path::Path) -> bool {
        let preparing = self.pending_update_for.as_ref().is_some_and(|(p, _)| p.path != path);
        let followed = self.flow.as_ref().is_some_and(|f| f.update.is_some() && f.project.path != path && f.in_flight());
        preparing || followed
    }

    /// The selected project's avatar asset updates, as last looked.
    pub(super) fn gallery_of(&self, path: &std::path::Path) -> Option<&Look> {
        self.asset_looks.get(path)
    }

    /// Update & upload: My Avatar and Toolkit brought up to date, the request written for My Avatar in Unity, the project opened.
    pub(super) fn update_item(&mut self, ctx: &egui::Context, project: &Project, update: &Update, server: orbiters_core::account::Server, origin: Rect) {
        let c = &update.carried;
        let item = ItemUpdate { asset_id: c.asset_id, name: c.name.clone(), from: c.version.clone(), to: update.latest.clone() };
        // One at a time (ST11): another project's update still followed is never dropped for this one.
        if self.update_elsewhere(&project.path) {
            return;
        }
        self.open_modal(ctx, Modal::Setup, origin);
        self.flow = None;
        self.pending = Some((project.name.clone(), c.avatar_name.clone(), true));
        self.pending_update = Some(item.clone());
        let avatar = Avatar { id: c.avatar_id.clone(), name: c.avatar_name.clone(), scene: c.scene.clone(), ..Avatar::default() };
        self.pending_update_for = Some((project.clone(), avatar.clone()));
        let project = project.clone();
        self.task(ctx, tr("Updating My Avatar and Toolkit…"), move || {
            // It ends in an upload of the avatar: leave for that first, from the project as it is now.
            let leave = orbiters_projects::unity6::authority::upload(&orbiters_projects::data_dir(), &project.path).map_err(|why| anyhow::anyhow!("{why}"))?;
            orbiters_projects::runtime()?.block_on(vpm::install_my_avatar(&orbiters_projects::vcc_dir(), &project.path))?;
            // An older My Avatar would add a second copy of the asset beside the one the avatar has.
            anyhow::ensure!(
                gallery_updates::my_avatar_updates_in_place(&project.path),
                "{}",
                tr!(
                    "Updating {name} from Orbiters - N4N0 needs My Avatar {version} or later, which is not out yet. Meanwhile, update it in Unity from My Avatar's window.",
                    name = item.name,
                    version = gallery_updates::MY_AVATAR_UPDATES_IN_PLACE
                )
            );
            Ok(Outcome::Setup(super::add_n4n0::ask(project, avatar, Some(item), server, leave, false)?))
        });
    }
}

impl State {
    /// Cancel in the set-up dialog: the request taken back while Unity has not answered it (it is then never asked), and the
    /// dialog closed. Answered already, Toolkit and My Avatar finish it in Unity: said, and the dialog goes on following it.
    pub(super) fn cancel_setup(&mut self, ctx: &egui::Context, cx: &mut Cx) {
        let asked = self.flow.as_ref().filter(|f| f.other_server().is_none()).and_then(|f| Some((f.project.path.clone(), f.sent.as_ref()?.id.clone())));
        let Some((path, id)) = asked else {
            // Nothing Unity will still ask (it is on the other server): nothing to take back, and nothing goes on once Unity closed.
            if let Some(f) = self.flow.as_mut() {
                f.unity.give_up();
            }
            self.close_modal(ctx);
            return;
        };
        match setup::withdraw(&path, &id) {
            Ok(true) => {
                cx.toasts.push(ctx, orbiters_ui::toast::Kind::Info, tr("Taken back: Unity will not ask it."));
                self.close_modal(ctx);
            }
            Ok(false) => self.error = Some(tr("Unity already started it: it finishes there, and this page follows along.").into()),
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }

    /// Ask again: the unanswered request taken back and written again under a new id, so that Toolkit opens a new question window
    /// (one lost in a script reload is never shown again, 2026-12-02). Answered meanwhile, it is followed instead.
    pub(super) fn ask_setup_again(&mut self) {
        let Some((path, sent)) = self.flow.as_ref().and_then(|f| Some((f.project.path.clone(), f.sent.clone()?))) else { return };
        let asked = orbiters_projects::unity6::authority::upload(&orbiters_projects::data_dir(), &path)
            .map_err(|why| anyhow::anyhow!("{why}"))
            .and_then(|leave| setup::ask_again(&path, &sent, &leave));
        match asked {
            Ok(Some(again)) => {
                if let Some(f) = self.flow.as_mut() {
                    f.request = Some(again.id.clone());
                    f.sent = Some(again);
                    f.progress = None;
                    f.since = Instant::now();
                    f.reached = None;
                    f.ended = false;
                }
            }
            Ok(None) => {
                if let Some(f) = self.flow.as_mut() {
                    f.progress = Some(setup::Progress::Working { step: None, asks: None, held: false });
                }
            }
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }

    /// The person says it is done in Unity: looked at once more, and believed ([`setup::said_done`]).
    pub(super) fn setup_done_in_unity(&mut self, ctx: &egui::Context, cx: &mut Cx) {
        let Some((path, sent)) = self.flow.as_ref().and_then(|f| Some((f.project.path.clone(), f.sent.clone()?))) else { return };
        match setup::said_done(&path, &sent) {
            Ok(now) => self.looked_at_setup(ctx, cx, &sent.id, now, true),
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }
}

/// What Try again of an Update & upload asks for: the same asset (by its id: two may share a name, REVIEW-2 F04) on the same avatar,
/// as the gallery offers it now; none when the gallery no longer offers it an update.
pub(super) fn retry_of(state: &State) -> Option<(Project, Update)> {
    let f = state.flow.as_ref()?;
    let wanted = f.update.as_ref()?;
    let look = state.gallery_of(&f.project.path)?;
    let u = look.updates.iter().find(|u| u.carried.avatar_id == f.avatar.id && u.carried.asset_id == wanted.asset_id)?;
    Some((f.project.clone(), u.clone()))
}

/// Whether the Orbiters repository has a My Avatar that updates in place (the view's newest version of it).
fn my_avatar_out(state: &State) -> bool {
    let view = state.view.arc();
    view.packages.iter().find(|p| p.name == "orbiters.myavatar").and_then(|p| p.versions.first()).is_some_and(|v| !gallery_updates::newer(gallery_updates::MY_AVATAR_UPDATES_IN_PLACE, v))
}

fn para(ui: &mut Ui, txt: Txt) {
    let w = ui.available_width();
    let galley = ui.painter().layout_job(txt.job(w));
    let (r, _) = ui.allocate_exact_size(vec2(w, galley.size().y), Sense::hover());
    ui.painter().galley(r.min, galley, theme::fg());
}

/// The notes shown folded: the newest release's first lines.
const FOLDED_LINES: usize = 4;

/// The card of the shown project's avatar assets with a newer release on the gallery; nothing when there is none.
pub(super) fn card(ui: &mut Ui, cx: &mut Cx, state: &mut State, project: &Project) {
    let Some(look) = state.gallery_of(&project.path).cloned() else { return };
    if look.updates.is_empty() {
        return;
    }
    let ctx = ui.ctx().clone();
    let can = look.in_place || my_avatar_out(state);
    let busy = state.running();
    let mut pressed: Option<(Update, Rect)> = None;
    let mut unfold: Option<Option<(String, u64)>> = None;
    art::card(ui, "avatar-assets", icons::CLOUD_ARROW_UP, tr("Avatar asset updates"), Some(look.updates.len().to_string()), |_, _| {}, |ui| {
        for (i, u) in look.updates.iter().enumerate() {
            if i > 0 {
                widgets::separator(ui);
            }
            let c = &u.carried;
            let key = (c.avatar_id.clone(), c.asset_id);
            let open = state.gallery_unfolded.as_ref() == Some(&key);
            ui.add_space(4.0);
            para(ui, Txt::new(tr!("{asset} {from} → {to}", asset = c.name, from = c.version, to = u.latest), 13.5).weight(weight::SEMIBOLD));
            para(ui, Txt::new(tr!("On {avatar}", avatar = c.avatar_name), 12.0).color(theme::fg_3()));
            // What changed since the version the avatar carries, newest first.
            let notes: Vec<String> = u
                .notes
                .iter()
                .filter(|r| !r.changelog.is_empty())
                .map(|r| format!("{}\n{}", tr!("Version {version}", version = r.version), r.changelog))
                .collect();
            let all = notes.join("\n\n");
            let folded: String = notes.first().map(|n| n.lines().take(FOLDED_LINES + 1).collect::<Vec<_>>().join("\n")).unwrap_or_default();
            let longer = all.lines().count() > folded.lines().count();
            if !all.is_empty() {
                ui.add_space(2.0);
                para(ui, Txt::new(if open { all.clone() } else { folded }, 12.5).color(theme::fg_2()).line_height(18.0));
            }
            let mut widths = vec![Button::new(tr("Update & upload")).icon(icons::CLOUD_ARROW_UP).size(Size::Sm).desired_width(ui)];
            if longer {
                widths.push(Button::new(tr("Every change")).size(Size::Sm).desired_width(ui));
            }
            let (spots, h) = widgets::flow(&widths, ui.available_width(), 32.0, 8.0);
            ui.add_space(4.0);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
            let at = Rect::from_min_size(r.min + spots[0], vec2(widths[0], 32.0));
            state.anchors.insert(format!("asset-update-{i}"), at);
            let b = Button::new(tr("Update & upload")).icon(icons::CLOUD_ARROW_UP).variant(Variant::Primary).size(Size::Sm).enabled(can && !busy && project.registered).id_salt(("asset-update", i));
            let hint = tr("Opens the project, updates the asset on the avatar with My Avatar, and opens the VRChat SDK's panel to upload it again");
            if widgets::activated(&b.show_at(ui, at).on_hover_text(hint)) {
                pressed = Some((u.clone(), at));
            }
            if longer {
                let at = Rect::from_min_size(r.min + spots[1], vec2(widths[1], 32.0));
                let b = Button::new(if open { tr("Fewer changes") } else { tr("Every change") }).variant(Variant::Ghost).size(Size::Sm).id_salt(("asset-notes", i));
                if widgets::activated(&b.show_at(ui, at)) {
                    unfold = Some((!open).then(|| key.clone()));
                }
            }
            if !can {
                ui.add_space(2.0);
                para(
                    ui,
                    Txt::new(
                        tr!("Needs My Avatar {version}, which is not out yet: until then, update it in Unity from My Avatar's window.", version = gallery_updates::MY_AVATAR_UPDATES_IN_PLACE),
                        12.0,
                    )
                    .color(theme::fg_3()),
                );
            }
            ui.add_space(4.0);
        }
    });
    if let Some(open) = unfold {
        state.gallery_unfolded = open;
    }
    if let Some((u, at)) = pressed {
        state.update_item(&ctx, project, &u, server(cx), at);
    }
}

/// What a project's card says of its avatars' asset updates (batch 1213, the owner: "When avatar asset updates are available, I
/// would like you to add an 'update' button in the avatar cards").
#[derive(Clone, Debug, PartialEq)]
pub(super) enum CardUpdate {
    #[cfg(target_os = "macos")]
    Rosetta,
    /// Newer releases on the gallery: the first, how many, and whether My Avatar can update them from here.
    Offer { first: Update, count: usize, can: bool },
    Packages,
    /// Its Update all waits for what runs now.
    Queued,
    /// Update & upload of this project under way: what it is at, in words.
    Working(String),
    /// Sequential batch package update currently running on this project (no modal dialog).
    BatchWorking(String),
    /// The asset is on the avatar at its new version: said so.
    Done(String),
    /// It stopped: why, in plain words.
    Failed(String),
}

/// The card's word on `project`: the Update & upload under way (or ended) for it first, else what the gallery offers.
pub(super) fn card_update(state: &State, project: &Project) -> Option<CardUpdate> {
    use super::dialogs::{stage_of, Stage};
    if state.batch_running.as_ref().is_some_and(|b| b.current == project.path) {
        return Some(CardUpdate::BatchWorking(tr("Updating packages…").to_string()));
    }
    if state.updates_wait(Some(&project.path)) {
        return Some(CardUpdate::Queued);
    }
    #[cfg(target_os = "macos")]
    if !project.missing && state.opening.rosetta_for(&project.path).is_some() {
        return Some(CardUpdate::Rosetta);
    }
    let packages = state.updates_of(&project.path).filter(|_| state.selected.as_ref() == Some(&project.path))
        .map_or_else(|| state.refresh_updates.packages(&project.path), |u| !u.updates.is_empty() || !u.all.targets.is_empty());
    let before_flow = state.pending_update.is_some() && state.pending.as_ref().is_some_and(|p| p.0 == project.name);
    if let Some(u) = state.flow.as_ref().filter(|f| f.project.path == project.path).and_then(|f| f.update.as_ref().map(|u| (f, u))).filter(|_| !before_flow) {
        let (f, item) = u;
        let said = match stage_of(Some(f), Instant::now()) {
            // Done: said, unless the gallery offers another update for this project (ST11: a done one never hides it).
            Stage::Done | Stage::Reached if !packages && !state.gallery_of(&project.path).is_some_and(|l| l.updates.iter().any(|u| u.carried.asset_id != item.asset_id || u.carried.avatar_id != f.avatar.id || gallery_updates::newer(&u.latest, &item.to))) => {
                let version = match &f.progress {
                    Some(setup::Progress::Reached { version }) => version.clone(),
                    _ => item.to.clone(),
                };
                return Some(CardUpdate::Done(tr!("{asset} {version} is on your avatar in Unity", asset = item.name, version = version)));
            }
            Stage::Done | Stage::Reached => String::new(),
            Stage::Failed | Stage::Declined => {
                let why = f.result.as_ref().map(|r| r.message.trim().to_string()).filter(|m| !m.is_empty());
                return Some(CardUpdate::Failed(why.unwrap_or_else(|| tr("The update did not finish").to_string())));
            }
            Stage::Gone => return Some(CardUpdate::Failed(tr("The request was taken back").to_string())),
            Stage::Lost => tr("Unity waits for your answer").to_string(),
            Stage::OtherServer => tr("Unity is on another Orbiters server").to_string(),
            // Short enough for the card beside its Details (the dialog says who does it, and where).
            Stage::Working => tr!("Updating {package} to {version}…", package = item.name, version = item.to),
            Stage::Confirm => tr("Confirm in Unity").to_string(),
            Stage::OpenUnity => tr("Open the project to continue").to_string(),
            Stage::Installing | Stage::Installed => tr("Updating My Avatar and Toolkit").to_string(),
        };
        if !said.is_empty() {
            return Some(CardUpdate::Working(said));
        }
    }
    if before_flow {
        return Some(CardUpdate::Working(tr("Updating My Avatar and Toolkit").to_string()));
    }
    let Some(look) = state.gallery_of(&project.path).filter(|l| !l.updates.is_empty()) else {
        return packages.then_some(CardUpdate::Packages);
    };
    let first = look.updates[0].clone();
    Some(CardUpdate::Offer { first, count: look.updates.len(), can: look.in_place || my_avatar_out(state) })
}

/// The width the card keeps at its right for [`card_button`], so its name and line never run under it.
pub(super) fn card_button_width(ui: &Ui, status: &CardUpdate) -> f32 {
    match card_button_of(status) {
        Some((label, icon, variant)) => button(&label, icon, variant).desired_width(ui) + 10.0,
        None => 0.0,
    }
}

/// The card button's words, icon and look for `status` (none once the update is done).
fn card_button_of(status: &CardUpdate) -> Option<(String, Option<&'static str>, Variant)> {
    Some(match status {
        CardUpdate::Queued => (tr("Waiting…").to_string(), Some(icons::CLOCK), Variant::Secondary),
        CardUpdate::Packages | CardUpdate::Offer { count: 1, .. } => (tr("Update").to_string(), Some(icons::CLOUD_ARROW_UP), Variant::Primary),
        CardUpdate::Offer { count, .. } => (orbiters_i18n::tr_n("{count} update", "{count} updates", *count as u64), Some(icons::CLOUD_ARROW_UP), Variant::Primary),
        CardUpdate::Working(_) => (tr("Details").to_string(), None, Variant::Secondary),
        #[cfg(target_os = "macos")]
        CardUpdate::Rosetta => return None,
        CardUpdate::BatchWorking(_) => return None,
        CardUpdate::Failed(_) => (tr("Try again").to_string(), Some(icons::ARROW_COUNTER_CLOCKWISE), Variant::Primary),
        CardUpdate::Done(_) => return None,
    })
}

fn button<'a>(label: &'a str, icon: Option<&'a str>, variant: Variant) -> Button<'a> {
    let b = Button::new(label).variant(variant).size(Size::Sm);
    match icon {
        Some(icon) => b.icon(icon),
        None => b,
    }
}

/// The card's Update (or its progress), at the right of its name in `body` (the card's text area): Update starts the same Update &
/// upload as the panel's Avatar asset updates card; while it runs, Details shows its dialog; stopped, Try again asks it again.
/// Several updates open the project's panel, where each has its own.
pub(super) fn card_button(ui: &mut Ui, cx: &mut Cx, state: &mut State, project: &Project, status: &CardUpdate, body: Rect, i: usize) {
    #[cfg(target_os = "macos")]
    if matches!(status, CardUpdate::Rosetta) {
        let at = Rect::from_min_max(pos2(body.left() + 16.0, body.top() + 56.0), pos2(body.right() - 16.0, body.bottom() - 10.0));
        let button = Button::new(tr("Install Rosetta")).icon(icons::DOWNLOAD_SIMPLE).size(Size::Sm).variant(Variant::Primary)
            .enabled(state.opening.installing().is_none()).id_salt(("card-rosetta", &project.path));
        state.anchors.insert(format!("card-rosetta-{i}"), at);
        if widgets::activated(&button.show_at(ui, at)) {
            state.install_rosetta(ui.ctx(), &project.path);
        }
        return;
    }
    let Some((label, icon, variant)) = card_button_of(status) else { return };
    let b = button(&label, icon, variant);
    let ctx = ui.ctx().clone();
    let w = b.desired_width(ui);
    let at = Rect::from_min_size(pos2(body.right() - 16.0 - w, body.top() + 32.0 - 15.0), vec2(w, 30.0));
    state.anchors.insert(format!("card-update-{i}"), at);
    let busy = state.running();
    let elsewhere = state.update_elsewhere(&project.path);
    let batch_busy = state.batch_running.is_some();
    let doing = matches!(status, CardUpdate::Queued).then(|| state.doing());
    let can_batch = state.has_batch_update(&project.path);
    let b = b.enabled(match status {
        CardUpdate::Offer { can, count: 1, .. } => *can && !busy && !elsewhere && project.registered,
        CardUpdate::Working(_) if batch_busy => false,
        CardUpdate::Failed(_) => !busy && !elsewhere,
        _ => true,
    });
    let resp = b.id_salt(("card-update", &project.path)).show_at(ui, at);
    let resp = match status {
        CardUpdate::Offer { first, count: 1, can } => {
            let c = &first.carried;
            let mut tip = format!(
                "{}\n{}\n\n{}",
                tr!("{asset} {from} → {to}", asset = c.name, from = c.version, to = first.latest),
                tr!("On {avatar}", avatar = c.avatar_name),
                tr("Opens the project, updates the asset on the avatar with My Avatar, and opens the VRChat SDK's panel to upload it again")
            );
            if !can {
                tip = tr!("Needs My Avatar {version}, which is not out yet: until then, update it in Unity from My Avatar's window.", version = gallery_updates::MY_AVATAR_UPDATES_IN_PLACE);
            } else if elsewhere {
                tip = tr("Another project's update is under way. This one can start once it is done.").to_string();
            }
            resp.on_hover_text(tip)
        }
        CardUpdate::Queued => resp.on_hover_text(tr!("Starts once this ends: {what}. Press to take it back.", what = doing.unwrap_or_default())),
        CardUpdate::Packages if can_batch => resp.on_hover_text(tr("Updates all ready packages in this project")),
        CardUpdate::Packages | CardUpdate::Offer { .. } => resp.on_hover_text(tr("Opens the project's panel, where each update has its own button")),
        _ => resp,
    };
    if !widgets::activated(&resp) {
        return;
    }
    match status {
        #[cfg(target_os = "macos")]
        CardUpdate::Rosetta => unreachable!(),
        CardUpdate::Offer { first, count: 1, .. } => state.update_item(&ctx, project, first, server(cx), at),
        CardUpdate::Queued => state.updates_back(Some(&project.path)),
        CardUpdate::Packages => {
            state.open(&ctx, project.path.clone());
            state.scroll_to_packages = true;
            if can_batch {
                state.start_update_all(&ctx, vec![(project.path.clone(), project.name.clone())]);
            }
        }
        CardUpdate::Offer { .. } => state.open(&ctx, project.path.clone()),
        CardUpdate::Working(_) if !batch_busy => state.open_modal(&ctx, Modal::Setup, at),
        CardUpdate::Working(_) => {}
        CardUpdate::Failed(_) => match retry_of(state) {
            Some((project, update)) => state.update_item(&ctx, &project, &update, server(cx), at),
            // The gallery no longer offers it: the dialog says where things stand.
            None => state.open_modal(&ctx, Modal::Setup, at),
        },
        CardUpdate::BatchWorking(_) | CardUpdate::Done(_) => {}
    }
}

/// The Packages card's last row: how often updates are looked for, and Check now.
pub(super) fn check_row(ui: &mut Ui, state: &mut State) {
    let ctx = ui.ctx().clone();
    let checking = state.view_loading() || state.ours_job.running() || state.refresh_updates.checking();
    let label = if checking { tr("Checking…") } else { tr("Check now") };
    let b = Button::new(label).icon(icons::ARROW_CLOCKWISE).variant(Variant::Secondary).size(Size::Sm).enabled(!checking && !state.running()).id_salt("check-now");
    let w = b.desired_width(ui).max(Button::new(tr("Check now")).icon(icons::ARROW_CLOCKWISE).size(Size::Sm).desired_width(ui));
    let mut pressed = false;
    widgets::field(ui, tr("Updates"), Some(tr("Orbiters packages and avatar assets are checked every 15 seconds, other repositories every half hour.")), w, |ui| {
        let r = Rect::from_min_size(pos2(ui.max_rect().right() - w, ui.max_rect().center().y - 16.0), vec2(w, 32.0));
        state.anchors.insert("check-now".into(), r);
        pressed = widgets::activated(&b.show_at(ui, r).on_hover_text(tr("Asks every package repository and the asset gallery again now")));
    });
    if pressed {
        state.check_now(&ctx);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use egui::{Event, PointerButton, RawInput, UiBuilder};
    use std::sync::Arc;

    /// The page run frame after frame on a screenshot scene, with no window and nothing of the person's.
    pub(in super::super) struct Harness {
        pub ctx: egui::Context,
        pub state: State,
        toasts: orbiters_ui::toast::Toasts,
        ctl: crate::backend::Ctl,
        snap: crate::state::Snapshot,
        frame: u32,
    }

    impl Harness {
        pub fn new(scene: &str) -> Self {
            let ctx = egui::Context::default();
            orbiters_ui::install(&ctx);
            let mut state = State::default();
            state.stage(&ctx, scene);
            let snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
            let mut h = Self { ctx, state, toasts: Default::default(), ctl: Arc::new(crate::screenshot::Still), snap, frame: 0 };
            h.frames(40);
            h
        }
        pub fn run(&mut self, events: Vec<Event>) {
            self.frame += 1;
            let view = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 820.0));
            let input = RawInput { screen_rect: Some(view), time: Some(self.frame as f64 / 60.0), events, ..Default::default() };
            let (state, toasts, ctl, snap) = (&mut self.state, &mut self.toasts, &self.ctl, &self.snap);
            let mut output = self.ctx.run_ui(input, |ui| {
                let mut cx = Cx { ctl, snap, toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 40.0, go: None };
                let mut child = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(pos2(230.0, 60.0), view.max - vec2(20.0, 20.0))));
                super::super::show(&mut child, &mut cx, state);
            });
            output.textures_delta.clear();
        }
        pub fn frames(&mut self, n: u32) {
            for _ in 0..n {
                self.run(vec![]);
            }
        }
        pub fn press(&mut self, anchor: &str) {
            let at = self.state.anchors.get(anchor).copied().unwrap_or_else(|| panic!("no {anchor}")).center();
            self.run(vec![Event::PointerMoved(at)]);
            for pressed in [true, false] {
                self.run(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
            }
            self.frames(2);
        }
        /// Scrolls the panel until `anchor` is in sight.
        pub fn bring(&mut self, anchor: &str) -> Rect {
            let view = Rect::from_min_max(pos2(230.0, 60.0), pos2(1260.0, 800.0));
            for _ in 0..30 {
                if let Some(r) = self.state.anchors.get(anchor).copied().filter(|r| view.contains_rect(*r)) {
                    return r;
                }
                let wheel = Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -200.0), phase: egui::TouchPhase::Move, modifiers: Default::default(), source: egui::MouseWheelSource::Wheel };
                self.run(vec![Event::PointerMoved(pos2(1050.0, 500.0)), wheel]);
                self.frames(10);
            }
            panic!("{anchor} never came in sight: {:?}", self.state.anchors.get(anchor));
        }
    }

    /// 2026-12-01: an asset the avatar carries has a newer release: its card, with Update & upload, which opens the set-up dialog in
    /// its update words; with a My Avatar too old and none newer, nothing starts. The Packages card has Check now.
    #[test]
    fn an_avatar_that_carries_n4n0_is_never_offered_add_n4n0() {
        // Batch 1203, the owner's case: the avatar with N4N0 shows its version, not Add N4N0; one with nothing known says so; one
        // without N4N0 keeps Add N4N0 and My Avatar only.
        let mut h = Harness::new("projects-n4n0-on");
        h.bring("n4n0-on-0");
        let has = |h: &Harness, k: &str| h.state.anchors.contains_key(k);
        assert!(!has(&h, "add-n4n0-0"), "it has N4N0 1.0.26");
        assert!(has(&h, "add-n4n0-1") && has(&h, "n4n0-unknown-1"), "not known: said, Add left (My Avatar updates what is there)");
        assert!(has(&h, "add-n4n0-2") && !has(&h, "n4n0-unknown-2"), "none: Add N4N0");
        // With a newer N4N0 on the gallery, its row offers the update, which goes the way of Update & upload.
        let mut h = Harness::new("projects-asset-update");
        h.bring("update-n4n0-0");
        assert!(!has(&h, "add-n4n0-0"));
        h.press("update-n4n0-0");
        assert!(matches!(h.state.modal, Some(Modal::Setup)));
        assert_eq!(h.state.pending_update.as_ref().map(|u| (u.asset_id, u.to.as_str())), Some((30, "1.0.25")));
    }

    #[test]
    fn an_avatar_asset_update_is_offered_with_update_and_upload() {
        let mut h = Harness::new("projects-asset-update");
        h.bring("asset-update-0");
        h.press("asset-update-0");
        assert!(matches!(h.state.modal, Some(Modal::Setup)), "the set-up dialog");
        assert_eq!(h.state.pending_update.as_ref().map(|u| (u.from.as_str(), u.to.as_str())), Some(("1.0.23", "1.0.25")));

        let mut h = Harness::new("projects-asset-update-old");
        h.bring("asset-update-0");
        h.press("asset-update-0");
        assert!(h.state.modal.is_none() && h.state.pending_update.is_none(), "greyed: My Avatar 0.10.2 is not out");

        let mut h = Harness::new("projects-asset-update");
        h.bring("check-now");
    }

    /// REVIEW-2 F04: Try again finds the asset by its id, not by its name: two assets of one avatar may share a name.
    #[test]
    fn try_again_updates_the_same_asset_by_its_id() {
        let ctx = egui::Context::default();
        let mut state = State::default();
        state.stage(&ctx, "projects-asset-updating");
        let look = state.asset_looks.get_mut(&state.flow.as_ref().unwrap().project.path).unwrap();
        let mut twin = look.updates[0].clone();
        twin.carried.asset_id = 77;
        twin.latest = "2.0.0".into();
        look.updates.insert(0, twin);
        state.flow.as_mut().unwrap().update.as_mut().unwrap().asset_id = 30;
        let (_, u) = retry_of(&state).expect("offered");
        assert_eq!((u.carried.asset_id, u.latest.as_str()), (30, "1.0.25"), "the asset of the flow, not the first of its name");
        state.flow.as_mut().unwrap().update.as_mut().unwrap().asset_id = 99;
        assert!(retry_of(&state).is_none(), "no longer offered: nothing retried");
    }

    /// Batch 1213: a project card offers its avatar's asset update itself, runs it the way Update & upload does, follows it, and
    /// ends with the new version or what went wrong with Try again (the same asset); a card with two offers opens its panel.
    #[test]
    fn a_project_card_updates_its_avatar_assets() {
        let mut h = Harness::new("projects-card-updates");
        let paths: Vec<PathBuf> = h.state.scan.projects.iter().filter(|p| p.registered && !p.avatars.is_empty()).map(|p| p.path.clone()).collect();
        let card = |h: &Harness, i: usize| card_update(&h.state, h.state.scan.projects.iter().find(|p| p.path == paths[i]).unwrap());
        assert!(matches!(card(&h, 0), Some(CardUpdate::Offer { count: 1, can: true, .. })));
        assert!(matches!(card(&h, 1), Some(CardUpdate::Offer { count: 2, .. })));
        h.press("card-update-0");
        assert!(matches!(h.state.modal, Some(Modal::Setup)), "the update flow's own dialog");
        assert_eq!(h.state.pending_update.as_ref().map(|u| (u.asset_id, u.from.as_str(), u.to.as_str())), Some((30, "1.0.19", "1.0.27")));
        assert!(matches!(card(&h, 0), Some(CardUpdate::Working(_))), "the card follows it");

        let mut h = Harness::new("projects-card-updates");
        h.press("card-update-1");
        assert!(h.state.modal.is_none() && h.state.pending_update.is_none(), "two updates: one button each, in the panel");
        assert_eq!(h.state.selected.as_ref(), Some(&paths[1]));

        let h = Harness::new("projects-card-updating");
        assert!(matches!(card(&h, 0), Some(CardUpdate::Working(_))));
        assert!(h.state.anchors.contains_key("card-update-0"), "Details, to open its dialog again");

        let mut h = Harness::new("projects-card-update-failed");
        match card(&h, 0) {
            Some(CardUpdate::Failed(why)) => assert!(why.contains("unsaved changes"), "{why}"),
            other => panic!("{other:?}"),
        }
        h.press("card-update-0");
        assert_eq!(h.state.pending_update.as_ref().map(|u| (u.asset_id, u.to.as_str())), Some((30, "1.0.27")), "Try again: the same asset");

        let h = Harness::new("projects-card-updated");
        match card(&h, 0) {
            Some(CardUpdate::Done(said)) => assert!(said.contains("1.0.27"), "{said}"),
            other => panic!("{other:?}"),
        }
        assert!(!h.state.anchors.contains_key("card-update-0"), "nothing left to press");
    }

    fn look_mut<'a>(state: &'a mut State, path: &std::path::Path) -> &'a mut Look {
        state.asset_looks.get_mut(path).expect("looked")
    }

    #[test]
    fn package_only_update_triggers_one_click_update_on_card_press() {
        // Clicking the green Update button on a project card immediately starts updating all ready
        // packages of that project in one click, without needing a second confirmation click.
        let mut h = Harness::new("projects-updates-plan");
        let project = h.state.scan.projects.iter().find(|p| Some(&p.path) == h.state.selected.as_ref()).unwrap().clone();
        h.state.fixture_scanning = true;
        h.frames(2);
        assert!(h.state.plan_open, "precondition: plan banner was open");
        assert!(matches!(card_update(&h.state, &project), Some(CardUpdate::Packages)));
        h.press("card-update-0");
        assert_eq!(h.state.selected.as_ref(), Some(&project.path));
        assert!(h.state.modal.is_none() && h.state.pending_update.is_none());
        assert!(!h.state.plan_open, "stale confirmation banner closes immediately when updating starts");
        let running = h.state.batch_running.as_ref().expect("one-click card Update immediately starts batch update");
        assert_eq!(running.current, project.path);
        assert_eq!(running.total, 1);
        assert!(matches!(card_update(&h.state, &project), Some(CardUpdate::BatchWorking(_))), "frame-0 Updating packages… feedback on the card");
        h.state.anchors.clear();
        h.frames(1);
        assert!(!h.state.anchors.contains_key("card-update-0"), "Update button hidden while updating");

        // SDK-only / held-back updates (updates non-empty, all.targets empty) still open the panel
        // safely without starting a no-op batch update.
        let mut h_sdk = Harness::new("projects-updates");
        let project = h_sdk.state.scan.projects.iter().find(|p| Some(&p.path) == h_sdk.state.selected.as_ref()).unwrap().clone();
        {
            let check = &mut h_sdk.state.updates.as_mut().unwrap().1;
            check.stable.all.targets.clear();
            check.prerelease.all.targets.clear();
        }
        h_sdk.frames(2);
        assert!(matches!(card_update(&h_sdk.state, &project), Some(CardUpdate::Packages)));
        h_sdk.press("card-update-0");
        assert!(h_sdk.state.batch_running.is_none(), "held-back/SDK-only updates must not start batch");

        let check = &mut h_sdk.state.updates.as_mut().unwrap().1;
        check.stable.updates.clear();
        check.prerelease.updates.clear();
        assert!(card_update(&h_sdk.state, &project).is_none(), "blocked versions alone never give the card a plain Update");
    }

    /// ST11: while one project's Update & upload is prepared, another project's waits, greyed with why, and starting it anyway
    /// changes nothing: the first is never forgotten while Unity may still work on it.
    #[test]
    fn one_projects_update_never_drops_anothers() {
        let mut h = Harness::new("projects-card-updates");
        let projects: Vec<Project> = h.state.scan.projects.iter().filter(|p| p.registered && !p.avatars.is_empty()).cloned().collect();
        h.press("card-update-0");
        assert_eq!(h.state.pending_update_for.as_ref().map(|(p, _)| p.path.clone()), Some(projects[0].path.clone()));
        assert!(h.state.update_elsewhere(&projects[1].path), "the other project waits");
        assert!(!h.state.update_elsewhere(&projects[0].path), "its own card is not held by itself");
        let other = h.state.gallery_of(&projects[1].path).expect("its offers").updates[0].clone();
        let before = h.state.pending_update.as_ref().map(|u| (u.asset_id, u.from.clone(), u.to.clone()));
        h.state.update_item(&h.ctx, &projects[1], &other, orbiters_core::account::Server::Development, Rect::NOTHING);
        assert_eq!(h.state.pending_update.as_ref().map(|u| (u.asset_id, u.from.clone(), u.to.clone())), before, "the first one kept");
        assert_eq!(h.state.pending_update_for.as_ref().map(|(p, _)| p.path.clone()), Some(projects[0].path.clone()));

        // Then followed in Unity, its dialog closed: still never replaced by another project's.
        let mut h = Harness::new("projects-card-updating");
        let following = h.state.flow.as_ref().unwrap().project.path.clone();
        let other = projects.iter().find(|p| p.path != following && h.state.gallery_of(&p.path).is_some_and(|l| !l.updates.is_empty())).expect("another offer").clone();
        assert!(h.state.update_elsewhere(&other.path));
        let update = h.state.gallery_of(&other.path).unwrap().updates[0].clone();
        h.state.update_item(&h.ctx, &other, &update, orbiters_core::account::Server::Development, Rect::NOTHING);
        assert_eq!(h.state.flow.as_ref().map(|f| f.project.path.clone()), Some(following), "the first one is still followed");
        assert!(h.state.pending_update.is_none());
    }

    /// ST12: an Update & upload whose preparation failed before Unity was asked ends: the card and the dialog say why, with Try
    /// again on the same asset, instead of "Updating" forever; other projects may update again.
    #[test]
    fn an_update_that_failed_before_unity_says_so_and_can_be_tried_again() {
        let mut h = Harness::new("projects-card-updates");
        let projects: Vec<Project> = h.state.scan.projects.iter().filter(|p| p.registered && !p.avatars.is_empty()).cloned().collect();
        h.press("card-update-0");
        // The preparation's own task (Toolkit and My Avatar changed, request written) comes back with what stopped it.
        h.state.action = Job::spawn(&h.ctx, || Err("Toolkit could not be updated: a file is in use".to_string()));
        for _ in 0..4000 {
            if h.state.action.poll().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        h.frames(3);
        let card = |h: &Harness| card_update(&h.state, h.state.scan.projects.iter().find(|p| p.path == projects[0].path).unwrap());
        match card(&h) {
            Some(CardUpdate::Failed(why)) => assert!(why.contains("in use"), "{why}"),
            other => panic!("still {other:?}"),
        }
        assert!(matches!(super::super::dialogs::stage_of(h.state.flow.as_ref(), Instant::now()), super::super::dialogs::Stage::Failed), "the dialog too");
        assert!(h.state.pending_update.is_none() && h.state.pending_update_for.is_none());
        assert!(!h.state.update_elsewhere(&projects[1].path), "nothing holds the other projects now");
        // The dialog closed, the card's Try again.
        let ctx = h.ctx.clone();
        h.state.close_modal(&ctx);
        h.frames(40);
        h.press("card-update-0");
        assert_eq!(h.state.pending_update.as_ref().map(|u| (u.asset_id, u.to.as_str())), Some((30, "1.0.27")), "Try again: the same asset");
    }

    /// ST11: a done update does not hide another update the gallery offers for the same project.
    #[test]
    fn a_done_update_never_hides_another_offer() {
        let offered = Harness::new("projects-card-updates");
        let mut h = Harness::new("projects-card-updated");
        let path = h.state.flow.as_ref().unwrap().project.path.clone();
        let mut more = offered.state.gallery_of(&path).expect("offered in the other scene").updates[0].clone();
        let look = look_mut(&mut h.state, &path);
        more.carried.asset_id = 77;
        more.carried.name = "Toolkit extras".into(); // i18n: not shown (test data)
        look.updates.push(more);
        h.frames(2);
        let card = card_update(&h.state, h.state.scan.projects.iter().find(|p| p.path == path).unwrap());
        assert!(matches!(card, Some(CardUpdate::Offer { .. })), "{card:?}");
    }

    /// Batch 1235 "Keep up to date": the gallery's switch keeps every project, a project's own takes it out again, and turning
    /// the gallery's off and on makes the projects follow it.
    #[test]
    fn keep_up_to_date_is_one_switch_for_all_and_one_per_project() {
        let mut h = Harness::new("projects-updates");
        let first = h.state.selected.clone().expect("a project shown");
        let other = h.state.scan.projects.iter().find(|p| p.registered && p.path != first).unwrap().path.clone();
        assert!(!h.state.keeps(&first) && !h.state.keeps(&other), "off until asked for");
        let (all, update) = (h.state.anchors["projects-keep-all"], h.state.anchors.get("projects-update-all").copied());
        assert!(update.is_none_or(|u| all.right() < u.left() && (all.center().y - u.center().y).abs() < 1.0), "beside Update all, never under it");
        h.press("projects-keep-all");
        assert!(h.state.keeps(&first) && h.state.keeps(&other));
        h.press("project-keep");
        assert!(!h.state.keeps(&first) && h.state.keeps(&other), "this one alone is taken out");
        h.press("projects-keep-all");
        assert!(!h.state.keeps(&other));
        h.press("project-keep");
        assert!(h.state.keeps(&first) && !h.state.keeps(&other), "this one alone is kept");
        h.press("projects-keep-all");
        assert!(h.state.keeps(&first) && h.state.keeps(&other));
    }

    #[test]
    fn update_all_button_shows_for_updatable_projects_and_disables_while_running() {
        // Hidden when no project has package updates ready.
        let h_none = Harness::new("projects-gallery");
        assert!(!h_none.state.anchors.contains_key("projects-update-all"));

        // Shown right-aligned on the "Your projects" row when projects have package updates.
        let h_ready = Harness::new("projects-update-all");
        let btn = h_ready.state.anchors.get("projects-update-all").copied().expect("Update all button rendered");
        let card0 = h_ready.state.anchors.get("card-0").copied().expect("first card");
        assert!(btn.bottom() <= card0.top() + 4.0, "Update all button sits above the cards on the section header row");
        assert!(btn.right() >= card0.right(), "Update all button is right-aligned on the section header row");

        // While running, shows busy progress and marks the active card as Working without allowing re-trigger.
        let mut h_busy = Harness::new("projects-updating-all");
        assert!(h_busy.state.running());
        assert!(h_busy.state.anchors.contains_key("projects-update-all"));
        let active = h_busy.state.scan.projects.iter().filter(|p| p.registered).nth(1).unwrap().clone();
        assert!(matches!(card_update(&h_busy.state, &active), Some(CardUpdate::BatchWorking(_))));
        let before = h_busy.state.batch_running.clone();
        h_busy.press("projects-update-all");
        assert_eq!(h_busy.state.batch_running, before, "re-triggering while running is ignored");
    }
}
