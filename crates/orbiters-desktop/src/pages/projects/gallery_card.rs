//! Updates seen at once (batch 1201 F).
//!
//! **Packages.** A Toolkit release did not show in the tab for up to half an hour: the repositories were asked again only once a
//! window and every 30 minutes. Orbiters' own listings are now asked every minute while a project is shown, and at once when
//! Orbiters' event stream says one changed (`vpm_listing_changed`, `Snapshot::listings_changed`): one conditional request each,
//! "not modified" until a version is published (`vpm::refresh_orbiters`). Other repositories keep their half hour. The Packages
//! card says so and has Check now, which asks every repository.
//!
//! **Avatar assets.** A gallery asset an avatar of the project carries (its manifest, `gallery_updates::carried`) with a newer
//! release on My Avatar's gallery: its card, with the notes of every release since, and Update & upload, which goes the way of
//! Add N4N0 (the set-up dialog): My Avatar and Toolkit brought up to date, a setup request that My Avatar runs in Unity (the asset
//! replaced in place, from My Avatar 0.10.2), the project opened, the VRChat SDK's panel on the avatar. The upload is the person's
//! own click in Unity.
use super::art;
use super::state::{server, Flow, Modal, Outcome, State};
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
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How often Orbiters' own listings are asked again while a project is shown.
const OURS_EVERY: Duration = Duration::from_secs(60);
/// How often the shown project's avatars are looked at again for N4N0 (two small local files).
const N4N0_EVERY: Duration = Duration::from_secs(10);
/// How often the gallery is asked again about a shown project's avatar assets.
const GALLERY_EVERY: Duration = Duration::from_secs(10 * 60);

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

/// The gallery's newer releases of what `path`'s avatars carry (on a worker: it asks Orbiters).
fn look(path: PathBuf, server: orbiters_core::account::Server) -> Result<Look, String> {
    let carried = gallery_updates::carried(&orbiters_core::paths::avatars_dir(), &path, server.n4n0_gallery_asset_id());
    let ids: BTreeSet<u64> = carried.iter().map(|c| c.asset_id).collect();
    let (mut offers, mut failed) = (HashMap::new(), None);
    for id in ids {
        match gallery_updates::offer(server.api(), id) {
            Ok(Some(offer)) => _ = offers.insert(id, offer),
            Ok(None) => {}
            Err(e) => failed = Some(format!("{e:#}")),
        }
    }
    if let (Some(e), true) = (failed, offers.is_empty() && !carried.is_empty()) {
        return Err(e);
    }
    let in_place = gallery_updates::my_avatar_updates_in_place(&path);
    Ok(Look { updates: gallery_updates::updates(&carried, &offers), path, in_place })
}

impl State {
    /// Orbiters' listings asked again when their time comes or Orbiters says one changed; the gallery asked about the shown
    /// project's avatars. Called on every frame the page shows.
    pub(super) fn poll_listings(&mut self, ctx: &egui::Context, cx: &mut Cx) {
        if self.fixture {
            return;
        }
        if let Some(changed) = self.ours_job.take() {
            // A version came out: the packages are read again, and the updates follow that look.
            if changed == Ok(true) {
                self.load_view(ctx, false);
                self.view_quiet = true;
            }
        }
        let told = cx.snap.listings_changed;
        let pushed = self.listings_seen.replace(told).is_some_and(|seen| seen != told);
        if self.selected.is_some() && !self.ours_job.running() && (pushed || self.ours_checked.is_none_or(|t| t.elapsed() >= OURS_EVERY)) {
            self.ours_checked = Some(Instant::now());
            self.ours_job = Job::spawn(ctx, || {
                orbiters_projects::runtime().and_then(|rt| rt.block_on(vpm::refresh_orbiters(&orbiters_projects::vcc_dir()))).map_err(|e| format!("{e:#}"))
            });
        }
        if let (Some(_), Some(checked)) = (&self.selected, self.ours_checked) {
            crate::pages::frame_in(ctx, OURS_EVERY.saturating_sub(checked.elapsed()).as_secs_f64());
        }
        if let Some((path, looked)) = self.gallery_job.take() {
            match looked {
                Ok(look) => self.gallery = Some(look),
                // Offline, or the gallery not answering: what was known stays, for this project only.
                Err(_) => self.gallery = self.gallery.take().filter(|l| l.path == path),
            }
        }
        let Some(path) = self.selected.clone() else { return };
        // Which avatars carry N4N0: local files only (My Avatar's ledger, the avatar manifests), read again often, as Unity may
        // change them at any time.
        if let Some((p, on)) = self.n4n0_job.take() {
            self.n4n0_on = Some((p, on));
        }
        let n4n0_due = self.n4n0_checked.as_ref().is_none_or(|(p, at)| *p != path || at.elapsed() >= N4N0_EVERY);
        if n4n0_due && !self.n4n0_job.running() {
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
        let due = self.gallery_checked.as_ref().is_none_or(|(p, at)| *p != path || at.elapsed() >= GALLERY_EVERY);
        if due && !self.gallery_job.running() {
            self.gallery_checked = Some((path.clone(), Instant::now()));
            let server = server(cx);
            self.gallery_job = Job::spawn(ctx, move || (path.clone(), look(path, server)));
        }
    }

    /// Check now: every repository asked again, and the gallery.
    pub(super) fn check_now(&mut self, ctx: &egui::Context) {
        self.repos_checked = Some(Instant::now());
        self.ours_checked = Some(Instant::now());
        self.gallery_checked = None;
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

    /// The selected project's avatar asset updates, as last looked.
    pub(super) fn gallery_of(&self, path: &std::path::Path) -> Option<&Look> {
        self.gallery.as_ref().filter(|l| l.path == path)
    }

    /// Update & upload: My Avatar and Toolkit brought up to date, the request written for My Avatar in Unity, the project opened.
    pub(super) fn update_item(&mut self, ctx: &egui::Context, project: &Project, update: &Update, server: orbiters_core::account::Server, origin: Rect) {
        let c = &update.carried;
        let item = ItemUpdate { asset_id: c.asset_id, name: c.name.clone(), from: c.version.clone(), to: update.latest.clone() };
        self.open_modal(ctx, Modal::Setup, origin);
        self.flow = None;
        self.pending = Some((project.name.clone(), c.avatar_name.clone(), true));
        self.pending_update = Some(item.clone());
        let avatar = Avatar { id: c.avatar_id.clone(), name: c.avatar_name.clone(), scene: c.scene.clone(), ..Avatar::default() };
        let (project, asset_id) = (project.clone(), c.asset_id);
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
            let wanted = setup::Item { kind: "gallery".into(), asset_id, version: Some(item.to.clone()), name: item.name.clone() };
            let request = setup::request_item(avatar.clone(), wanted, server.api(), env!("ORBITERS_VERSION"))?;
            setup::write(&project.path, &request, &leave)?;
            let unity_open = orbiters_projects::unity_open(&project.path);
            Ok(Outcome::Setup(Flow { project, avatar, request: Some(request.id.clone()), unity_open, result: None, packages_only: false, acknowledged: false, warning: leave.warning, update: Some(item), sent: Some(request), progress: None, since: Instant::now() }))
        });
    }
}

impl State {
    /// Cancel in the set-up dialog: the request taken back while Unity has not answered it (it is then never asked), and the
    /// dialog closed. Answered already, Toolkit and My Avatar finish it in Unity: said, and the dialog goes on following it.
    pub(super) fn cancel_setup(&mut self, ctx: &egui::Context, cx: &mut Cx) {
        let Some((path, id)) = self.flow.as_ref().and_then(|f| Some((f.project.path.clone(), f.sent.as_ref()?.id.clone()))) else {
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
                }
            }
            Ok(None) => {
                if let Some(f) = self.flow.as_mut() {
                    f.progress = Some(setup::Progress::Working { step: None, asks: None });
                }
            }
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

/// The Packages card's last row: how often updates are looked for, and Check now.
pub(super) fn check_row(ui: &mut Ui, state: &mut State) {
    let ctx = ui.ctx().clone();
    let checking = state.view_loading() || state.ours_job.running() || state.gallery_job.running();
    let label = if checking { tr("Checking…") } else { tr("Check now") };
    let b = Button::new(label).icon(icons::ARROW_CLOCKWISE).variant(Variant::Secondary).size(Size::Sm).enabled(!checking && !state.running()).id_salt("check-now");
    let w = b.desired_width(ui).max(Button::new(tr("Check now")).icon(icons::ARROW_CLOCKWISE).size(Size::Sm).desired_width(ui));
    let mut pressed = false;
    widgets::field(ui, tr("Updates"), Some(tr("Orbiters' packages are looked for every minute while a project is open here, other repositories every half hour.")), w, |ui| {
        let r = Rect::from_min_size(pos2(ui.max_rect().right() - w, ui.max_rect().center().y - 16.0), vec2(w, 32.0));
        state.anchors.insert("check-now".into(), r);
        pressed = widgets::activated(&b.show_at(ui, r).on_hover_text(tr("Asks every package repository and the asset gallery again now")));
    });
    if pressed {
        state.check_now(&ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        fn press(&mut self, anchor: &str) {
            let at = self.state.anchors.get(anchor).copied().unwrap_or_else(|| panic!("no {anchor}")).center();
            self.run(vec![Event::PointerMoved(at)]);
            for pressed in [true, false] {
                self.run(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
            }
            self.frames(2);
        }
        /// Scrolls the panel until `anchor` is in sight.
        fn bring(&mut self, anchor: &str) -> Rect {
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
        let look = state.gallery.as_mut().unwrap();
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
}
