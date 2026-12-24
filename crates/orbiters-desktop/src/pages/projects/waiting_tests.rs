//! Batch 1236, the owner's two reports, with the page's own steps on made-up projects.
use super::dialogs::{stage_of, Stage};
use super::gallery_card::tests::Harness;
use super::state::Outcome;
use super::waiting::Work;
use crate::pages::Job;
use orbiters_core::account::Server;
use orbiters_projects::updates;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The page's one action, held until told to end.
fn held(h: &mut Harness) -> mpsc::Sender<Result<Outcome, String>> {
    let (tx, rx) = mpsc::channel();
    h.state.action = Job::spawn(&h.ctx, move || rx.recv().unwrap_or_else(|e| Err(e.to_string())));
    tx
}
fn end(h: &mut Harness, tx: mpsc::Sender<Result<Outcome, String>>, how: Result<Outcome, String>) {
    tx.send(how).ok().unwrap();
    for _ in 0..400 {
        if !h.state.action.running() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    h.frames(3);
}

/// A: Update all pressed while Mixer is being added used to be dropped without a word.
#[test]
fn update_all_pressed_while_mixer_goes_in_runs_right_after_it() {
    let mut h = Harness::new("projects-mixer");
    let p = h.state.scan.projects.iter().find(|p| Some(&p.path) == h.state.selected.as_ref()).unwrap().clone();
    let tx = held(&mut h);
    let ctx = h.ctx.clone();
    h.state.start_update_all(&ctx, vec![(p.path.clone(), p.name.clone())]);
    assert!(h.state.batch_running.is_none(), "one at a time");
    end(&mut h, tx, Ok(Outcome::Changed("Mixer is in the project".into())));
    assert_eq!(h.state.batch_running.as_ref().map(|b| b.current.clone()), Some(p.path), "it waited, then ran");
}

/// B: Unity's tools on the other server is not "The setup needs a look": it has a way on.
#[test]
fn unity_on_the_other_server_is_not_a_failed_setup() {
    let mut h = Harness::new("projects-setup-failed");
    let f = h.state.flow.as_mut().unwrap();
    f.result.as_mut().unwrap().message =
        "Orbiters - N4N0 uses the production server but Unity's Orbiters tools use the development one: switch them to production (Orbiters settings) and ask again.".into();
    assert_ne!(stage_of(h.state.flow.as_ref(), Instant::now()), Stage::Failed);
}

fn shown(h: &Harness) -> orbiters_projects::discovery::Project {
    h.state.scan.projects.iter().find(|p| Some(&p.path) == h.state.selected.as_ref()).unwrap().clone()
}
/// Update all's end, as its worker sends it.
fn updates_end(h: &mut Harness, summary: updates::BatchSummary) {
    let (tx, rx) = mpsc::channel();
    h.state.batch_rx = Some(rx);
    tx.send(super::state::BatchEvent::Done(summary)).ok().unwrap();
    h.frames(3);
}

/// A, the other way round, with the buttons: Add Mixer pressed while Update all runs waits, says so, can be taken back, and
/// goes in right after, once.
#[test]
fn mixer_pressed_during_update_all_waits_its_turn_and_can_be_taken_back() {
    let mut h = Harness::new("projects-mixer");
    let p = shown(&h);
    let ctx = h.ctx.clone();
    h.state.start_update_all(&ctx, vec![(p.path.clone(), p.name.clone())]);
    h.frames(2);
    h.bring("add-mixer");
    h.press("add-mixer");
    assert!(h.state.mixer_waits(&p.path));
    h.bring("add-mixer");
    h.press("add-mixer");
    assert!(!h.state.mixer_waits(&p.path), "taken back");
    h.press("add-mixer");
    assert!(h.state.mixer_waits(&p.path));
    updates_end(&mut h, updates::BatchSummary { updated: 1, ..Default::default() });
    assert!(h.state.batch_running.is_none() && matches!(h.state.line.now, Some(Work::Mixer(_))), "its turn");
    assert!(!h.state.mixer_waits(&p.path), "once");
}

/// A, the owner's very presses: Add Mixer meets tools that hold the older Toolkit, Update all waits behind it. The updates bring
/// them along and Mixer goes in after; the same conflict a second time is shown, not tried for ever.
#[test]
fn mixer_held_by_old_tools_goes_in_after_the_updates_that_wait() {
    let mut h = Harness::new("projects-mixer");
    let p = shown(&h);
    let ctx = h.ctx.clone();
    h.state.add_mixer(&ctx, &p);
    let tx = held(&mut h);
    h.state.start_update_all(&ctx, vec![(p.path.clone(), p.name.clone())]);
    end(&mut h, tx, Ok(Outcome::Conflict(p.path.clone(), Default::default())));
    assert!(h.state.conflict.is_none(), "no question: what waits answers it");
    assert_eq!(h.state.batch_running.as_ref().map(|b| b.current.clone()), Some(p.path.clone()));
    assert!(h.state.mixer_waits(&p.path));
    updates_end(&mut h, updates::BatchSummary { updated: 1, ..Default::default() });
    assert!(matches!(h.state.line.now, Some(Work::Mixer(_))));
    let tx = held(&mut h);
    h.state.start_update_all(&ctx, vec![(p.path.clone(), p.name.clone())]);
    end(&mut h, tx, Ok(Outcome::Conflict(p.path.clone(), Default::default())));
    assert!(h.state.conflict.is_some(), "shown, with its plan");
    assert!(h.state.batch_running.is_none() && h.state.updates_wait(Some(&p.path)), "the question first");
}

/// A: what was not done is said with why, stays through the next work, and one press goes on with it.
#[test]
fn what_was_not_done_is_said_and_one_press_goes_on() {
    let mut h = Harness::new("projects-n4n0-on");
    let p = shown(&h);
    let ctx = h.ctx.clone();
    h.state.add_mixer(&ctx, &p);
    let tx = held(&mut h);
    h.state.start_update_all(&ctx, vec![(p.path.clone(), p.name.clone())]);
    end(&mut h, tx, Err("orbiters.cc did not answer".into()));
    assert!(h.state.batch_running.is_some(), "the updates do not wait for it");
    let failed = updates::Failed { path: p.path.clone(), name: p.name.clone(), why: "a file is in use".into() };
    updates_end(&mut h, updates::BatchSummary { failed: vec![failed], ..Default::default() });
    let why: Vec<&str> = h.state.line.undone.iter().map(|u| u.why.as_str()).collect();
    assert_eq!(why, ["orbiters.cc did not answer", "a file is in use"]);
    assert!(h.state.error.is_none(), "said once");
    h.press("undone-0");
    assert!(matches!(h.state.line.now, Some(Work::Mixer(_))));
    assert_eq!(h.state.line.undone.len(), 1);
}

/// B: N4N0 stopped while My Avatar was being installed. The dialog went on saying "Installing"; it says why, the avatar's row says it
/// is not on it, and packages that have to change with it lead on to N4N0 once they did.
#[test]
fn n4n0_stopped_before_unity_says_so_and_goes_on() {
    let mut h = Harness::new("projects-n4n0-on");
    let p = shown(&h);
    let (a, ctx) = (p.avatars[0].clone(), h.ctx.clone());
    let add = |h: &mut Harness| h.state.install(&ctx, p.clone(), a.clone(), true, Server::Production, egui::Rect::NOTHING);
    add(&mut h);
    let tx = held(&mut h);
    end(&mut h, tx, Err("orbiters.cc did not answer".into()));
    assert_eq!(stage_of(h.state.flow.as_ref(), Instant::now()), Stage::Failed);
    assert_eq!(h.state.half_added(&p.path, &a.id), Some(Stage::Failed));
    add(&mut h);
    let tx = held(&mut h);
    end(&mut h, tx, Ok(Outcome::Conflict(p.path.clone(), Default::default())));
    let then = h.state.conflict.as_ref().and_then(|c| c.then.clone());
    assert!(matches!(then, Some(Work::Add { nano: true, .. })));
    // The plan applied, as its dialog does.
    h.state.modal = None;
    h.state.line.then = then;
    let tx = held(&mut h);
    end(&mut h, tx, Ok(Outcome::Changed("2 packages updated".into())));
    assert!(matches!(h.state.pending_add, Some(Work::Add { nano: true, .. })), "N4N0 goes on by itself");
}

/// What Toolkit does with the requests of a project whose Unity tools are on `unity` (ProjectSetupRequests.cs, 0.5.31): asks, and
/// only once accepted looks at the server.
fn toolkit(project: &Path, unity: Server, accept: bool) {
    let dir = project.join("UserSettings/Orbiters/SetupRequests");
    for file in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().to_string();
        let Some(id) = name.strip_suffix(".json").filter(|n| !n.contains('.')) else { continue };
        let request: serde_json::Value = serde_json::from_slice(&std::fs::read(file.path()).unwrap()).unwrap();
        if !accept {
            continue;
        }
        let (status, message) = if request["server"] == unity.api() {
            ("done", "N4N0 1.0.30 added to Canine.")
        } else {
            ("failed", "Orbiters - N4N0 uses the production server but Unity's Orbiters tools use the development one: switch them to production (Orbiters settings) and ask again.")
        };
        let result = serde_json::json!({"schema":1,"id":id,"status":status,"message":message,"finishedUtc":"2026-12-24T10:00:00Z","installed":[]});
        std::fs::write(dir.join(format!("{id}.result.json")), result.to_string()).unwrap();
        std::fs::remove_file(file.path()).unwrap();
    }
}

/// B, whole, on a made-up project: Unity on the test server is seen before anything is asked; one switch, and the request goes
/// through. Not answered, it waits however long; pressed twice, it is asked once; refused by a Unity that did not see the switch, it is
/// the same way on, not a failure.
#[test]
fn n4n0_goes_through_a_unity_that_was_on_the_other_server() {
    use orbiters_projects::{avatars::Avatar, discovery::Project, setup, unity6::authority, unity_server};
    let temp = std::env::temp_dir().join(format!("orbiters-add-n4n0-{}", std::process::id()));
    let path = temp.join("Canine");
    for dir in ["Assets", "Packages", "ProjectSettings"] {
        std::fs::create_dir_all(path.join(dir)).unwrap();
    }
    std::fs::write(path.join("ProjectSettings/ProjectVersion.txt"), "m_EditorVersion: 2022.3.22f1\n").unwrap();
    std::fs::write(path.join("Packages/vpm-manifest.json"), r#"{"dependencies":{},"locked":{}}"#).unwrap();
    let project = Project { path: path.clone(), name: "Canine".into(), unity: "2022.3.22f1".into(), registered: true, ..Project::default() };
    let avatar = Avatar { id: "avtr_4f3b5bc4-87f0-4872-bc7e-22c5c071fdcf".into(), name: "Canine".into(), scene: "Assets/Canine.unity".into(), ..Avatar::default() };
    let ask = |switched| {
        let leave = authority::upload(&orbiters_projects::data_dir(), &path).unwrap();
        super::add_n4n0::ask(project.clone(), avatar.clone(), None, Server::Production, leave, switched).unwrap()
    };
    let requests = || std::fs::read_dir(path.join("UserSettings/Orbiters/SetupRequests")).into_iter().flatten().count();
    unity_server::switch(Server::Development).unwrap();
    let flow = ask(false);
    assert_eq!(stage_of(Some(&flow), Instant::now()), Stage::OtherServer);
    assert_eq!((flow.other_server(), requests()), (Some(Server::Development), 0), "nothing asked that Unity would refuse");
    // The one press.
    unity_server::switch(super::add_n4n0::opposite(flow.other_server().unwrap())).unwrap();
    let mut flow = ask(true);
    assert_eq!(requests(), 1);
    flow = { drop(flow); ask(true) };
    assert_eq!(requests(), 1, "asked once, not once per press");
    let later = Instant::now() + Duration::from_secs(3600);
    toolkit(&path, Server::Production, false);
    assert_eq!(setup::progress(&path, flow.sent.as_ref().unwrap()).unwrap(), setup::Progress::Waiting);
    flow.unity_open = true;
    assert_eq!(stage_of(Some(&flow), later), Stage::Lost, "still waited for an hour later");
    // A Unity that still answers from the test server.
    toolkit(&path, Server::Development, true);
    let setup::Progress::Answered(refused) = setup::progress(&path, flow.sent.as_ref().unwrap()).unwrap() else { panic!("answered") };
    flow.result = Some(refused);
    assert_eq!(stage_of(Some(&flow), later), Stage::OtherServer);
    let mut flow = ask(true);
    toolkit(&path, Server::Production, true);
    let setup::Progress::Answered(done) = setup::progress(&path, flow.sent.as_ref().unwrap()).unwrap() else { panic!("answered") };
    flow.result = Some(done);
    assert_eq!(stage_of(Some(&flow), later), Stage::Done);
    std::fs::remove_dir_all(&temp).unwrap();
}
