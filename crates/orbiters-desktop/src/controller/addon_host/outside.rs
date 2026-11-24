//! Everything the host does for its add-on that anybody could notice, each with the leave it takes: a [`Permit`] for what is
//! done here and now, a [`Handoff`] for what is sent (asked as it goes), a [`TakingBack`] for what only ends or gives back what is the add-on's
//! own. Nothing else of the host does any of it (`tests_permit.rs` holds the source to that).

use super::permit::{Live, Permit, TakingBack};
use super::*;
use crate::controller::launcher::{MacMachine, Machine};
use crate::controller::paced_publish::Job;
use crate::controller::through::Through;
use crate::roster::SideMark;
use orbiters_core::handoff::Handoff;
use orbiters_core::osc::{Latest, OscValue};
use orbiters_core::world_feedback::Origin;
use orbiters_n4n0_core::feedback::FeedbackAsk;

/// How a VRChat is started.
pub(super) enum Spawn<'a> {
    /// Through Steam, or beside others by VRChat's own launcher.
    Plain(&'a dyn Machine),
    Beside(&'a dyn Machine),
    /// This computer's one start (a Mac), with what was reserved for it.
    Shared(&'a MacMachine, Option<u64>),
}

pub(super) enum Spawned {
    Started,
    Launch(u64),
}

pub(super) trait Outside: Send + Sync {
    // ---- sent ----

    /// A private instance of `world`, made by the VRChat account `account`, while it is the one signed in in the app.
    fn make_instance(&self, handoff: Handoff, ctl: &Shared, account: &str, world: &str, region: &str) -> anyhow::Result<String>;
    /// Asks the program to quit that very session (`args`).
    fn quit(&self, handoff: Handoff, program: &Path, args: &[String]) -> Result<(), Refusal>;

    // ---- done here ----

    fn reserve(&self, permit: &Permit, mac: &MacMachine, own: Option<u64>) -> Result<u64, super::super::obelisk_cli::Refused>;
    fn spawn(&self, permit: &Permit, how: Spawn, args: &[String]) -> Result<Spawned, Refusal>;
    /// A VRChat left running is the add-on's again.
    fn bind(&self, permit: &Permit, ctl: &Shared, mark: SideMark);
    fn lend(&self, permit: &Permit, ctl: &Shared, mark: &SideMark, values: Latest, camera: Option<bool>, lasts: Duration) -> Option<u64>;
    /// VRChat's camera put at `pose` in that game, sent: `false`, and nothing, when it was not.
    fn place(&self, permit: &Permit, ctl: &Shared, game: &Live, pose: [f32; 6]) -> bool;
    fn environment(&self, permit: &Permit, ctl: &Shared, development: bool);
    fn publish(&self, permit: &Permit, pacer: &Arc<Pacer>, job: Job);
    fn delete(&self, permit: &Permit, ctl: &Shared, dir: &Path, everything: bool) -> anyhow::Result<u64>;
    /// `number`: what it is told of by when it went.
    fn label(&self, permit: &Permit, ctl: &Shared, origin: Origin, number: u64, ask: FeedbackAsk) -> bool;
    fn refresh(&self, permit: &Permit, ctl: &Shared, world: &str);
    /// Starts sending one capture as a world's 3D view, or pictures of it: the upload's number.
    /// (`hashes`: what those files hold, as the person was asked about them: no other bytes go.)
    #[allow(clippy::too_many_arguments)]
    fn share(&self, permit: &Permit, ctl: &Shared, to: Through, world: String, name: String, paths: Vec<PathBuf>, hashes: Vec<String>, capture: bool) -> anyhow::Result<u64>;
    fn projects(&self, permit: &Permit, ctl: &Shared);

    // ---- given back ----

    fn stop_recording(&self, back: &TakingBack, ctl: &Shared, serial: u64);
    fn unreserve(&self, back: &TakingBack, mac: &MacMachine, token: u64);
    fn return_camera(&self, back: &TakingBack, ctl: &Shared, loan: u64);
    /// Labels of the add-on's that are not sent yet and that `keep` says no to are not sent.
    fn unlabel(&self, back: &TakingBack, ctl: &Shared, keep: &dyn Fn(u64, u64) -> bool);
}

/// How long the program may take to say a quit was taken.
const QUIT_LIMIT: Duration = Duration::from_secs(20);

pub(super) struct Real;

impl Outside for Real {
    fn make_instance(&self, handoff: Handoff, ctl: &Shared, account: &str, world: &str, region: &str) -> anyhow::Result<String> {
        Ok(ctl.vrchat_source().create_private_instance(account, handoff, world, region)?)
    }

    fn quit(&self, handoff: Handoff, program: &Path, args: &[String]) -> Result<(), Refusal> {
        handoff.now().map_err(|_| Refusal::GameGone)?;
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut code = None;
        let ran = super::super::obelisk_cli::run_for(program, &args, QUIT_LIMIT, |line| {
            if let Some(c) = serde_json::from_str::<serde_json::Value>(line).ok().and_then(|v| (v["event"] == "error").then(|| v["code"].as_str().map(str::to_owned)).flatten()) {
                code = Some(c);
            }
        });
        match (ran, code.as_deref()) {
            (_, Some("not_running")) => Ok(()),
            (_, Some("other_session")) => Err(Refusal::NotYours),
            (_, Some(other)) => Err(Refusal::CloseFailed(format!("The engine did not take the request to quit: {other}."))), // i18n: not shown (an AI client reads it)
            (Err(e), None) => Err(Refusal::CloseFailed(session::plain(format!("The engine could not be asked to quit VRChat: {e}")))), // i18n: not shown (an AI client reads it)
            (Ok(()), None) => Ok(()),
        }
    }

    fn reserve(&self, _permit: &Permit, mac: &MacMachine, own: Option<u64>) -> Result<u64, super::super::obelisk_cli::Refused> {
        mac.play().reserve(mac.library(), own)
    }

    fn spawn(&self, _permit: &Permit, how: Spawn, args: &[String]) -> Result<Spawned, Refusal> {
        match how {
            Spawn::Plain(machine) => machine.start(args).map(|()| Spawned::Started).map_err(|e| Refusal::StartFailed(session::plain(e))),
            Spawn::Beside(machine) => machine.start_beside(args).map(|()| Spawned::Started).map_err(|e| Refusal::StartFailed(session::plain(e))),
            Spawn::Shared(mac, token) => mac.start_launch_reserved(args, token).map(Spawned::Launch).map_err(session::refused),
        }
    }

    fn bind(&self, _permit: &Permit, ctl: &Shared, mark: SideMark) {
        ctl.sides.put(mark);
    }

    fn lend(&self, _permit: &Permit, ctl: &Shared, mark: &SideMark, values: Latest, camera: Option<bool>, lasts: Duration) -> Option<u64> {
        ctl.lend_camera(mark, values, camera, lasts)
    }

    fn place(&self, _permit: &Permit, ctl: &Shared, game: &Live, pose: [f32; 6]) -> bool {
        ctl.place_camera(game, pose)
    }

    fn environment(&self, permit: &Permit, ctl: &Shared, development: bool) {
        // Who is signed in is held until it is switched, and no longer: the switch moves the account, which waits for that.
        let acting = permit.end_acting();
        ctl.update_settings(move |s| {
            s.development = development;
            drop(acting);
        });
    }

    fn publish(&self, _permit: &Permit, pacer: &Arc<Pacer>, job: Job) {
        pacer.add(job);
    }

    fn delete(&self, _permit: &Permit, ctl: &Shared, dir: &Path, everything: bool) -> anyhow::Result<u64> {
        crate::upload_prep::forget(dir);
        let result = if everything { orbiters_core::cleanup::delete_session(dir, &mut |_| {}) } else { orbiters_core::cleanup::drop_recording(dir, &mut |_| {}) };
        ctl.bump_library();
        result
    }

    fn label(&self, _permit: &Permit, ctl: &Shared, origin: Origin, number: u64, ask: FeedbackAsk) -> bool {
        ctl.label_from(origin, number, ask)
    }

    fn refresh(&self, _permit: &Permit, ctl: &Shared, world: &str) {
        ctl.world_feedback_ask(FeedbackAsk::Show { world: world.into() });
    }

    fn share(&self, _permit: &Permit, ctl: &Shared, to: Through, world: String, name: String, paths: Vec<PathBuf>, hashes: Vec<String>, capture: bool) -> anyhow::Result<u64> {
        if capture {
            ctl.upload_preview_as(to, world, name, paths.into_iter().next().unwrap_or_default())
        } else {
            ctl.upload_pictures_as(to, world, name, paths, Some(hashes))
        }
    }

    fn projects(&self, _permit: &Permit, ctl: &Shared) {
        ctl.update(|s| s.projects_changed = s.projects_changed.wrapping_add(1));
    }

    fn stop_recording(&self, _back: &TakingBack, ctl: &Shared, serial: u64) {
        if let Err(e) = ctl.stop_capture(super::super::StopOf::Recording(serial)) {
            eprintln!("a recording of the add-on's could not be stopped: {e:#}"); // i18n: not shown (diagnostics)
        }
    }

    fn unreserve(&self, _back: &TakingBack, mac: &MacMachine, token: u64) {
        mac.play().unreserve(token);
    }

    fn return_camera(&self, _back: &TakingBack, ctl: &Shared, loan: u64) {
        ctl.return_camera(loan);
    }

    fn unlabel(&self, _back: &TakingBack, ctl: &Shared, keep: &dyn Fn(u64, u64) -> bool) {
        ctl.keep_labels_from(keep);
    }
}

/// What this computer has of the person's worlds, as the host reads it: their library, their projects, their upload records.
pub(super) trait Library: Send + Sync {
    fn world(&self, ctl: &Shared, world: &str) -> Option<crate::worlds::VisitedWorld>;
    /// Whether a Unity project here makes that world.
    fn is_projects_world(&self, world: &str) -> bool;
    /// The capture in `dir` as Photos & captures shares it.
    fn entry(&self, server: orbiters_core::account::Server, dir: &Path) -> Option<crate::controller::shares::Entry>;
    /// The capture in `dir` published to `server` before, by the upload records here.
    fn published(&self, server: orbiters_core::account::Server, dir: &Path) -> Option<PublishSeen>;
    /// What a file holds (its SHA-256); `None`: it cannot be read.
    fn hash_of(&self, path: &Path) -> Option<String>;
    /// What the 3D view of the capture in `dir` is now.
    fn result_of(&self, dir: &Path) -> String;
    /// Whether its gallery card on Orbiters would be left without a picture if `dir` went.
    fn card_needs(&self, dir: &Path) -> bool;
    fn visits(&self) -> orbiters_core::visited::History;
    fn other_account(&self, server: orbiters_core::account::Server) -> bool;
}

/// This computer's.
pub(super) struct Here;

impl Library for Here {
    fn world(&self, ctl: &Shared, world: &str) -> Option<crate::worlds::VisitedWorld> {
        let sessions_dir = ctl.with_settings(|s| s.sessions_dir.clone());
        crate::worlds::load(&sessions_dir).into_iter().find(|w| w.id == world)
    }

    fn is_projects_world(&self, world: &str) -> bool {
        orbiters_projects::discovery::cached().projects.iter().any(|p| !p.missing && p.worlds.iter().any(|w| w.id.eq_ignore_ascii_case(world)))
    }

    fn entry(&self, server: orbiters_core::account::Server, dir: &Path) -> Option<crate::controller::shares::Entry> {
        super::super::shares::session_entry(dir, server)
    }

    fn published(&self, server: orbiters_core::account::Server, dir: &Path) -> Option<PublishSeen> {
        let records = super::super::shares::uploads(server);
        records.into_iter().find(|(path, item)| path == dir && item.kind == orbiters_core::shares::Kind::Capture).map(|(_, item)| super::super::paced_publish::done(server, &item))
    }

    fn hash_of(&self, path: &Path) -> Option<String> {
        // Read once for as long as it is that very file, unchanged.
        type Read = (orbiters_projects::owned::FileId, u64, std::time::SystemTime, String);
        static READ: Mutex<Vec<(PathBuf, Read)>> = Mutex::new(Vec::new());
        let meta = std::fs::symlink_metadata(path).ok().filter(|m| m.is_file())?;
        let (id, length, modified) = (orbiters_projects::owned::id_of(path).ok()?, meta.len(), meta.modified().ok()?);
        if let Some((_, (.., hash))) = READ.lock().unwrap().iter().find(|(p, (i, l, m, _))| p == path && (*i, *l, *m) == (id, length, modified)) {
            return Some(hash.clone());
        }
        let hash = orbiters_core::visited::sha256_file(path).ok()?;
        let mut read = READ.lock().unwrap();
        read.retain(|(p, _)| p != path);
        if read.len() >= 200 {
            read.remove(0);
        }
        read.push((path.into(), (id, length, modified, hash.clone())));
        Some(hash)
    }

    fn result_of(&self, dir: &Path) -> String {
        format!("{:?}", crate::upload_prep::ResultIdentity::read(dir))
    }

    fn card_needs(&self, dir: &Path) -> bool {
        super::super::shares::card_needs_folder(dir)
    }

    fn visits(&self) -> orbiters_core::visited::History {
        orbiters_core::visited::History::load(&orbiters_core::visited::history_file())
    }

    fn other_account(&self, server: orbiters_core::account::Server) -> bool {
        orbiters_core::account::modified(server).is_some()
    }
}

impl Controller {
    /// VRChat's camera put at `pose` in `game`, over OSC: on the app's own route when its camera is the one the app follows, which
    /// does not change meanwhile, and known to be there once that was sent (a 3D picture starts from it, whether or not VRChat
    /// says it back: it says where its camera is when it moves; what it does for a pose sent to it is not measured); else to
    /// where that game's own start said it takes input. `false`, and nothing: not sent, or it records.
    fn place_camera(&self, game: &Live, pose: [f32; 6]) -> bool {
        let _one = self.lend_gate.lock().unwrap_or_else(|e| e.into_inner());
        let args = || pose.iter().map(|v| rosc::OscType::Float(*v)).collect::<Vec<_>>();
        if self.sides.target().map(|t| t.pid) == Some(game.pid) {
            if self.is_capturing() || !self.with_osc(|o| o.send(super::super::burst::POSE, args())).is_some_and(|sent| sent.is_ok()) {
                return false;
            }
            let values = pose.iter().map(|v| OscValue::Float(*v)).collect();
            self.osc_values.lock().unwrap().latest.record(super::super::burst::POSE.to_string(), values, orbiters_core::clock::now_ns());
            return true;
        }
        if !matches!(game.seat, Seat::Beside { .. }) {
            return false;
        }
        let packet = rosc::OscPacket::Message(rosc::OscMessage { addr: super::super::burst::POSE.to_string(), args: args() });
        let send = |bytes: &[u8]| std::net::UdpSocket::bind(("127.0.0.1", 0)).and_then(|s| s.send_to(bytes, ("127.0.0.1", game.mark.osc_in))).is_ok();
        rosc::encoder::encode(&packet).is_ok_and(|bytes| send(&bytes))
    }
}
