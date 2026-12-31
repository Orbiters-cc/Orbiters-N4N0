//! The way of a setup request through Unity (batch 1236): Add N4N0 ended with nothing on the avatar and "The setup needs a
//! look", because Unity's Orbiters tools were on the test server while N4N0 was on Orbiters, which Toolkit says only after
//! the person accepted. So the two are compared before anything is asked, one press puts Unity on N4N0's server and goes on;
//! a Unity open meanwhile does not see it, so nothing is asked of it: it is closed and opened again first. Unity open already is brought to the front once, the
//! request is followed with the dialog closed, and the avatar's row says what is half done and goes on with it.
use super::dialogs::{stage_of, Stage};
use super::gallery_card::ItemUpdate;
use super::state::{Flow, Modal, Outcome, State};
use crate::pages::Cx;
use orbiters_core::account::Server;
use orbiters_i18n::tr;
use orbiters_projects::avatars::Avatar;
use orbiters_projects::discovery::Project;
use orbiters_projects::editor::Session;
use orbiters_projects::unity6::authority::{self, Handoff};
use orbiters_projects::{setup, unity_server};
use orbiters_ui::toast::Kind;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

/// Unity as a request meets it.
#[derive(Clone, Debug)]
pub(super) struct Unity {
    /// The server its Orbiters tools were on when the request was to be asked: another one than N4N0's, so it was not.
    pub other: Option<Server>,
    /// The switch is turned: the Unity open now does not see it, one opened again does.
    pub switched: bool,
    /// Its window is to be brought to the front, once.
    pub front: bool,
    /// It is closing, to be opened again for the request.
    pub reopening: bool,
    /// The editor that has to go ([`Session::pid`]); another one after it was opened by the person.
    pub leaving: Option<u32>,
    /// It could not be asked to close: the person closes it, and it is only watched for.
    pub by_hand: bool,
    /// The switch is turned with every Unity closed ([`unity_server::WITH_UNITY_CLOSED`]).
    pub closed_first: bool,
    /// Its Toolkit is asked, and turns the switch itself once the person says so there ([`unity_server::switches_itself`]).
    pub itself: bool,
    /// Taken back by the person, or the project is gone: what runs for it asks nothing any more.
    pub given_up: Arc<AtomicBool>,
}
impl Default for Unity {
    fn default() -> Self {
        Self { other: None, switched: false, front: false, reopening: false, leaving: None, by_hand: false, closed_first: unity_server::WITH_UNITY_CLOSED, itself: false, given_up: Default::default() }
    }
}
impl Unity {
    /// Nothing goes on once Unity closed.
    pub(super) fn give_up(&mut self) {
        self.reopening = false;
        self.by_hand = false;
        self.given_up.store(true, Ordering::SeqCst);
    }
}

pub(super) fn opposite(server: Server) -> Server {
    match server {
        Server::Production => Server::Development,
        Server::Development => Server::Production,
    }
}

impl Flow {
    /// The server Unity is on when it is not N4N0's: known before asking, or from Toolkit's answer.
    pub(super) fn other_server(&self) -> Option<Server> {
        let failed = self.result.as_ref().filter(|r| r.status == setup::Status::Failed);
        let said = failed.and_then(|r| if self.refused_there() { self.unity_said(r) } else { unity_server::said_unity_server(&r.message) });
        said.or(self.unity.other.filter(|_| self.result.is_none()))
    }

    /// Unity's own words for it (Toolkit 0.5.32 and later): it can turn the switch itself, asked again.
    pub(super) fn refused_there(&self) -> bool {
        self.result.as_ref().is_some_and(|r| r.status == setup::Status::Failed && r.reason.as_deref() == Some(setup::OTHER_SERVER))
    }

    /// The server such an answer names; one it does not name well is the other one than was asked for.
    fn unity_said(&self, result: &setup::ResultFile) -> Option<Server> {
        let asked = self.sent.as_ref().and_then(|r| unity_server::of_api(&r.server));
        let unity = result.unity_server.as_deref().and_then(unity_server::of_api);
        unity.filter(|u| Some(*u) != asked).or_else(|| asked.map(opposite))
    }
}

/// Asks Unity for `item` (N4N0 when none) on `avatar`, whose project has My Avatar and Toolkit: the request written, unless
/// Unity's tools are on another server than `server` (nothing is written then: Unity would refuse it once accepted). A Unity open
/// with a Toolkit that turns the switch itself is asked all the same: the person answers there.
pub(super) fn ask(project: Project, avatar: Avatar, item: Option<ItemUpdate>, server: Server, leave: Handoff, switched: bool) -> anyhow::Result<Flow> {
    let open = orbiters_projects::unity_open(&project.path);
    ask_with(open, project, avatar, item, server, leave, switched)
}

/// [`ask`], Unity open on the project or not.
pub(super) fn ask_with(unity_open: bool, project: Project, avatar: Avatar, item: Option<ItemUpdate>, server: Server, leave: Handoff, switched: bool) -> anyhow::Result<Flow> {
    let request = match &item {
        Some(u) => {
            let wanted = setup::Item { kind: "gallery".into(), asset_id: u.asset_id, version: Some(u.to.clone()), name: u.name.clone() };
            setup::request_item(avatar.clone(), wanted, server.api(), env!("ORBITERS_VERSION"))?
        }
        None => setup::request(avatar.clone(), server.n4n0_gallery_asset_id().unwrap_or(0), server.api(), env!("ORBITERS_VERSION"))?,
    };
    // The switch may be right and the Unity open on this project older than its turn: it would refuse the request all the same.
    let unseen = unity_server::unseen_by(&project.path, server);
    let switched = switched || unseen;
    let other = unity_server::other_than(server).or_else(|| unseen.then(|| opposite(server)));
    let itself = other.is_some() && unity_open && unity_server::switches_itself(&project.path);
    let other = other.filter(|_| !itself);
    if other.is_none() {
        // Pressed before and not answered: asked once, not once per press.
        setup::withdraw_earlier(&project.path, &request)?;
        setup::write(&project.path, &request, &leave)?;
    } else {
        leave.still(&project.path).map_err(|why| anyhow::anyhow!("{why}"))?;
    }
    let sent = other.is_none().then_some(request);
    Ok(Flow {
        project,
        avatar,
        request: sent.as_ref().map(|r| r.id.clone()),
        unity_open,
        result: None,
        packages_only: false,
        acknowledged: false,
        warning: leave.warning,
        update: item,
        unity: Unity { other, switched, itself, front: unity_open && sent.is_some(), ..Unity::default() },
        sent,
        progress: None,
        since: Instant::now(),
        reached: None,
        ended: false,
    })
}

/// [`ask`] once Unity's switch is right, unless the person took it back meanwhile: then nothing is left for Unity to ask.
pub(super) fn ask_unless(given_up: &AtomicBool, project: Project, avatar: Avatar, item: Option<ItemUpdate>, server: Server) -> anyhow::Result<Outcome> {
    let leave = authority::upload(&orbiters_projects::data_dir(), &project.path).map_err(|why| anyhow::anyhow!("{why}"))?;
    if given_up.load(Ordering::SeqCst) {
        return Ok(Outcome::Picked(None));
    }
    let path = project.path.clone();
    let flow = ask(project, avatar, item, server, leave, true)?;
    if let Some(id) = flow.request.as_ref().filter(|_| given_up.load(Ordering::SeqCst)) {
        setup::withdraw(&path, id)?;
        return Ok(Outcome::Picked(None));
    }
    Ok(Outcome::Setup(flow))
}

impl State {
    /// The one press of "Unity is on another server": Unity's tools on N4N0's server, then the request, then Unity.
    pub(super) fn switch_unity(&mut self, ctx: &egui::Context) {
        if self.running() {
            return;
        }
        let Some((flow, other)) = self.flow.as_mut().and_then(|f| f.other_server().map(|other| (f, other))) else { return };
        let (project, avatar, item, server) = (flow.project.clone(), flow.avatar.clone(), flow.update.clone(), opposite(other));
        // (One more press after it was taken back is a new try.)
        flow.unity.given_up = Default::default();
        let given_up = flow.unity.given_up.clone();
        self.task(ctx, tr("Connecting Unity to N4N0's server…"), move || {
            unity_server::switch(server)?;
            ask_unless(&given_up, project, avatar, item, server)
        });
    }

    /// Unity said it is on the other server, and its Toolkit can change that: asked once more, on the person's press only.
    pub(super) fn ask_there(&mut self, ctx: &egui::Context) {
        if self.running() {
            return;
        }
        let Some((flow, other)) = self.flow.as_mut().and_then(|f| f.other_server().map(|other| (f, other))) else { return };
        let (project, avatar, item) = (flow.project.clone(), flow.avatar.clone(), flow.update.clone());
        flow.unity.given_up = Default::default();
        let given_up = flow.unity.given_up.clone();
        self.task(ctx, tr("Asking Unity again…"), move || ask_unless(&given_up, project, avatar, item, opposite(other)));
    }

    /// The way on is a press in Unity's own window, which is open.
    pub(super) fn unity_asks_itself(&self) -> bool {
        self.flow.as_ref().is_some_and(|f| f.refused_there() && self.session(&f.project.path).open())
    }

    /// Unity's answer came: a refusal in an older Toolkit's words, with a newer one installed, is a Unity that has not loaded it.
    pub(super) fn note_refusal(&self) {
        let Some(f) = self.flow.as_ref().filter(|f| f.other_server().is_some() && !f.refused_there()) else { return };
        if let Some(pid) = self.session(&f.project.path).pid() {
            unity_server::note_old_tools(&f.project.path, pid);
        }
    }

    /// Unity has to be closed, and opened again, for its server to change: the one open on this project always.
    pub(super) fn unity_must_close(&self) -> bool {
        self.flow.as_ref().is_some_and(|f| self.session(&f.project.path).open()) || !self.unity_elsewhere().is_empty()
    }

    /// The other projects open in Unity, where they stand in the way of the change too.
    pub(super) fn unity_elsewhere(&self) -> Vec<String> {
        let Some(f) = self.flow.as_ref().filter(|f| f.unity.closed_first) else { return vec![] };
        self.scan.projects.iter().filter(|p| p.path != f.project.path && self.session(&p.path).open()).map(|p| p.name.clone()).collect()
    }

    /// Unity has to start again for its server: the switch turned where an open Unity leaves it alone, then this project's
    /// Unity asked to close as its close button does (it asks whether to save), and opened again with the request waiting.
    pub(super) fn reopen_for_setup(&mut self, ctx: &egui::Context) {
        let Some((other, closed_first, project)) = self.flow.as_ref().and_then(|f| Some((f.other_server()?, f.unity.closed_first, f.project.clone()))) else { return };
        if !closed_first {
            // Nothing is closed for a switch that could not be turned.
            if let Err(e) = unity_server::switch(opposite(other)) {
                self.error = Some(format!("{e:#}"));
                return;
            }
        }
        let session = self.session(&project.path);
        if let Some(f) = self.flow.as_mut() {
            f.unity.switched |= !closed_first;
            f.unity.reopening = true;
            f.unity.leaving = session.pid();
            f.unity.by_hand = false;
        }
        if matches!(session, Session::Open { .. }) {
            self.save_and_exit(ctx, &project);
        }
    }

    /// Unity was not asked to close (its window not found, macOS refusing): never ended instead. The person closes it.
    pub(super) fn close_by_hand(&mut self) {
        if let Some(f) = self.flow.as_mut().filter(|f| f.unity.reopening) {
            f.unity.by_hand = true;
        }
    }

    /// What follows from Unity's window for the request: brought to the front once, or, once the Unity that had to go is gone,
    /// the request written, once, for the next one (opened here, or by the person already).
    pub(super) fn poll_setup(&mut self, ctx: &egui::Context) {
        let Some((project, unity)) = self.flow.as_ref().map(|f| (f.project.clone(), f.unity.clone())) else { return };
        let session = self.session(&project.path);
        if unity.reopening {
            if !self.scan.projects.iter().any(|p| p.registered && p.path == project.path) {
                // Removed from the list meanwhile: nothing goes on, and nothing was asked.
                if let Some(mut f) = self.flow.take() {
                    f.unity.give_up();
                }
                if matches!(self.modal, Some(Modal::Setup)) {
                    self.close_modal(ctx);
                }
                return;
            }
            let on = match session {
                Session::Closed => true,
                // Opened again by the person: it read the switch, unless that waits for every Unity to be closed.
                Session::Open { pid } if Some(pid) != unity.leaving && !unity.closed_first => true,
                // The person kept it open (Cancel on its save question); one that could not be asked is waited for.
                Session::Open { .. } if !unity.by_hand => {
                    if let Some(f) = self.flow.as_mut() {
                        f.unity.reopening = false;
                    }
                    false
                }
                _ => false,
            };
            // (Another project's Unity still open is the person's to close, where it is in the way; it goes on by itself then.)
            if on && !self.running() && self.unity_elsewhere().is_empty() {
                if let Some(f) = self.flow.as_mut() {
                    f.unity.reopening = false;
                }
                self.switch_unity(ctx);
            }
        } else if unity.front && session.open() && !self.editor_action.running() {
            if let Some(f) = self.flow.as_mut() {
                f.unity.front = false;
            }
            self.show_editor(ctx, &project);
        }
    }

    /// The request moved on: said when its dialog is closed and it ended.
    pub(super) fn setup_moved(&mut self, ctx: &egui::Context, cx: &mut Cx) {
        if matches!(self.modal, Some(Modal::Setup)) || self.flow.as_ref().is_none_or(|f| f.update.is_some()) {
            return;
        }
        let several = self.flow.as_ref().and_then(|f| f.result.as_ref()).and_then(|r| super::several::told(r, "N4N0")?.headline);
        let said = match stage_of(self.flow.as_ref(), Instant::now()) {
            Stage::Done if several.is_some() => (Kind::Success, several.as_deref().unwrap_or_default()),
            Stage::Failed if several.is_some() => (Kind::Warning, several.as_deref().unwrap_or_default()),
            Stage::Done | Stage::Reached => (Kind::Success, tr("N4N0 is on your avatar in Unity")),
            Stage::OtherServer => (Kind::Info, tr("Unity is on another Orbiters server: press Continue on the avatar")),
            Stage::Failed => (Kind::Error, tr("N4N0 is not on the avatar yet: press Continue on the avatar")),
            _ => return,
        };
        cx.toasts.push(ctx, said.0, said.1);
        self.acknowledge_result(ctx);
    }

    /// N4N0 begun on the avatar `id` of the project at `path` and not on it yet: where it stands.
    pub(super) fn half_added(&self, path: &Path, id: &str) -> Option<Stage> {
        let f = self.flow.as_ref().filter(|f| f.update.is_none() && !f.packages_only && f.project.path == path && f.avatar.id == id)?;
        let stage = stage_of(Some(f), Instant::now());
        matches!(stage, Stage::OpenUnity | Stage::Confirm | Stage::Lost | Stage::Working | Stage::OtherServer | Stage::Failed).then_some(stage)
    }
}
