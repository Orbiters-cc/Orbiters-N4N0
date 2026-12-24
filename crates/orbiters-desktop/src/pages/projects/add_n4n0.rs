//! The way of a setup request through Unity (batch 1236): Add N4N0 ended with nothing on the avatar and "The setup needs a
//! look", because Unity's Orbiters tools were on the test server while N4N0 was on Orbiters, which Toolkit says only after
//! the person accepted. So the two are compared before anything is asked, one press puts Unity on N4N0's server and goes on;
//! a Unity that still answers from the other one is opened again. Unity open already is brought to the front once, the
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
use std::time::Instant;

/// Unity as a request meets it.
#[derive(Clone, Debug, Default)]
pub(super) struct Unity {
    /// The server its Orbiters tools were on when the request was to be asked: another one than N4N0's, so it was not.
    pub other: Option<Server>,
    /// The person had it switched for this request.
    pub switched: bool,
    /// Its window is to be brought to the front, once.
    pub front: bool,
    /// It is closing, to be opened again for the request.
    pub reopening: bool,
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
        let said = self.result.as_ref().filter(|r| r.status == setup::Status::Failed).and_then(|r| unity_server::said_unity_server(&r.message));
        said.or(self.unity.other.filter(|_| self.result.is_none()))
    }
}

/// Asks Unity for `item` (N4N0 when none) on `avatar`, whose project has My Avatar and Toolkit: the request written, unless
/// Unity's tools are on another server than `server` (nothing is written then: Unity would refuse it once accepted).
pub(super) fn ask(project: Project, avatar: Avatar, item: Option<ItemUpdate>, server: Server, leave: Handoff, switched: bool) -> anyhow::Result<Flow> {
    let request = match &item {
        Some(u) => {
            let wanted = setup::Item { kind: "gallery".into(), asset_id: u.asset_id, version: Some(u.to.clone()), name: u.name.clone() };
            setup::request_item(avatar.clone(), wanted, server.api(), env!("ORBITERS_VERSION"))?
        }
        None => setup::request(avatar.clone(), server.n4n0_gallery_asset_id().unwrap_or(0), server.api(), env!("ORBITERS_VERSION"))?,
    };
    let other = unity_server::other_than(server);
    if other.is_none() {
        // Pressed before and not answered: asked once, not once per press.
        setup::withdraw_earlier(&project.path, &request)?;
        setup::write(&project.path, &request, &leave)?;
    } else {
        leave.still(&project.path).map_err(|why| anyhow::anyhow!("{why}"))?;
    }
    let unity_open = orbiters_projects::unity_open(&project.path);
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
        unity: Unity { other, switched, front: unity_open && sent.is_some(), reopening: false },
        sent,
        progress: None,
        since: Instant::now(),
    })
}

impl State {
    /// The one press of "Unity is on another server": Unity's tools on N4N0's server, then the request, then Unity.
    pub(super) fn switch_unity(&mut self, ctx: &egui::Context) {
        let Some((flow, other)) = self.flow.as_ref().and_then(|f| Some((f, f.other_server()?))) else { return };
        let (project, avatar, item, server) = (flow.project.clone(), flow.avatar.clone(), flow.update.clone(), opposite(other));
        self.task(ctx, tr("Connecting Unity to N4N0's server…"), move || {
            unity_server::switch(server)?;
            let leave = authority::upload(&orbiters_projects::data_dir(), &project.path).map_err(|why| anyhow::anyhow!("{why}"))?;
            Ok(Outcome::Setup(ask(project, avatar, item, server, leave, true)?))
        });
    }

    /// Unity has to be closed before its server changes: on a Mac always, elsewhere when it did not see the change.
    pub(super) fn unity_must_close(&self) -> bool {
        self.flow.as_ref().is_some_and(|f| (unity_server::WITH_UNITY_CLOSED || f.unity.switched) && self.session(&f.project.path).open()) || !self.unity_elsewhere().is_empty()
    }

    /// The other projects open in Unity, where they stand in the way of the change too.
    pub(super) fn unity_elsewhere(&self) -> Vec<String> {
        let Some(f) = self.flow.as_ref().filter(|_| unity_server::WITH_UNITY_CLOSED) else { return vec![] };
        self.scan.projects.iter().filter(|p| p.path != f.project.path && self.session(&p.path).open()).map(|p| p.name.clone()).collect()
    }

    /// Unity has to start again for its server: closed (it asks whether to save), then opened again with the request waiting.
    pub(super) fn reopen_for_setup(&mut self, ctx: &egui::Context) {
        let Some(project) = self.flow.as_mut().map(|f| {
            f.unity.reopening = true;
            f.project.clone()
        }) else {
            return;
        };
        if self.session(&project.path).open() {
            self.save_and_exit(ctx, &project);
        }
    }

    /// What follows from Unity's window for the request: brought to the front once, or opened again once it closed.
    pub(super) fn poll_setup(&mut self, ctx: &egui::Context) {
        let Some((project, unity)) = self.flow.as_ref().map(|f| (f.project.clone(), f.unity.clone())) else { return };
        let session = self.session(&project.path);
        if unity.reopening {
            match session {
                // (Another project's Unity still open is the person's to close; it goes on by itself then.)
                Session::Closed if !self.running() && self.unity_elsewhere().is_empty() => {
                    if let Some(f) = self.flow.as_mut() {
                        f.unity.reopening = false;
                    }
                    self.switch_unity(ctx);
                }
                // The person kept it open (Cancel on its save question).
                Session::Open { .. } => {
                    if let Some(f) = self.flow.as_mut() {
                        f.unity.reopening = false;
                    }
                }
                _ => {}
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
        let said = match stage_of(self.flow.as_ref(), Instant::now()) {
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
