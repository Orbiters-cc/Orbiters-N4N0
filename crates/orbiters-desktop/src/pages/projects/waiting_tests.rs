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
    for _ in 0..4000 {
        if h.state.action.poll().is_some() {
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
    use orbiters_projects::{setup, unity6::authority, unity_server};
    let _one = one_switch();
    let (temp, project, avatar) = made_up("asked");
    let path = project.path.clone();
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

/// Unity's switch is one for the test process: one test turns it at a time.
fn one_switch() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}
/// A made-up project with one avatar, in a folder of the test's.
fn made_up(name: &str) -> (std::path::PathBuf, orbiters_projects::discovery::Project, orbiters_projects::avatars::Avatar) {
    use orbiters_projects::{avatars::Avatar, discovery::Project};
    let temp = std::env::temp_dir().join(format!("orbiters-add-n4n0-{name}-{}", std::process::id()));
    let path = temp.join("Canine");
    for dir in ["Assets", "Packages", "ProjectSettings"] {
        std::fs::create_dir_all(path.join(dir)).unwrap();
    }
    std::fs::write(path.join("ProjectSettings/ProjectVersion.txt"), "m_EditorVersion: 2022.3.22f1\n").unwrap();
    std::fs::write(path.join("Packages/vpm-manifest.json"), r#"{"dependencies":{},"locked":{}}"#).unwrap();
    let project = Project { path, name: "Canine".into(), unity: "2022.3.22f1".into(), registered: true, ..Project::default() };
    let avatar = Avatar { id: "avtr_4f3b5bc4-87f0-4872-bc7e-22c5c071fdcf".into(), name: "Canine".into(), scene: "Assets/Canine.unity".into(), ..Avatar::default() };
    (temp, project, avatar)
}

/// The dialog of a made-up project, its Unity (process 10) on the test server, as Windows has it: the switch may be turned with
/// Unity open, and that Unity does not see it.
struct Reopen {
    h: Harness,
    temp: std::path::PathBuf,
    path: std::path::PathBuf,
    _one: std::sync::MutexGuard<'static, ()>,
}
impl Reopen {
    fn new(name: &str, open: bool, closed_first: bool) -> Self {
        let _one = one_switch();
        let (temp, project, avatar) = made_up(name);
        orbiters_projects::unity_server::switch(Server::Development).unwrap();
        let mut h = Harness::new("projects-setup-other-server");
        let path = project.path.clone();
        h.state.scan.projects.push(project.clone());
        let f = h.state.flow.as_mut().unwrap();
        (f.project, f.avatar, f.unity.closed_first) = (project, avatar, closed_first);
        let mut r = Self { h, temp, path, _one };
        r.see(open.then_some(10));
        r
    }
    /// What the next look at the editors sees of this project's.
    fn see(&mut self, pid: Option<u32>) {
        use orbiters_projects::editor::Event;
        let next = self.h.state.session(&self.path).next(Event::Seen(pid.map(|p| (p, false))));
        self.h.state.sessions.insert(self.path.clone(), (next, None));
        self.look();
    }
    /// The page's own step, its work run for real (nothing here is a real Unity: the switch is a file of the test's).
    fn look(&mut self) {
        let ctx = self.h.ctx.clone();
        self.h.state.fixture = false;
        self.h.state.poll_setup(&ctx);
        self.h.state.fixture = true;
    }
    /// The one press of the dialog.
    fn press(&mut self) {
        self.h.frames(3);
        self.h.press("setup-other-server");
    }
    /// The work under way ended: the flow it made, when it made one. It writes files through to the disk and looks at every program that
    /// runs, which on a busy computer takes what it takes: the clock is only against one that never ends.
    fn done(&mut self) -> Option<super::state::Flow> {
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(120) {
            assert!(!self.h.state.action.died(), "it broke");
            if let Some(done) = self.h.state.action.take() {
                return match done.unwrap() {
                    Outcome::Setup(flow) => Some(flow),
                    _ => None,
                };
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("it never ended")
    }
    fn requests(&self) -> usize {
        std::fs::read_dir(self.path.join("UserSettings/Orbiters/SetupRequests")).into_iter().flatten().count()
    }
    /// Nothing asked of Unity, and nothing under way that would.
    fn quiet(&self) -> bool {
        self.requests() == 0 && !self.h.state.action.running()
    }
    fn waits(&self) -> bool {
        self.h.state.flow.as_ref().is_some_and(|f| f.unity.reopening)
    }
    /// The request is written once, and stays one however often the page looks after.
    fn goes_on_once(&mut self) {
        let flow = self.done().expect("asked");
        assert!(flow.request.is_some() && flow.other_server().is_none());
        assert_eq!(self.requests(), 1);
        self.h.state.flow = Some(flow);
        for pid in [None, Some(12), Some(12)] {
            self.see(pid);
            assert!(!self.h.state.action.running(), "once");
        }
        assert_eq!(self.requests(), 1, "once");
    }
}
impl Drop for Reopen {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.temp);
    }
}
fn unitys() -> Option<Server> {
    orbiters_projects::unity_server::current()
}

/// Unity open: the press turns the switch and asks nothing of that Unity, which is asked to close; once it is gone the request
/// is written, once.
#[test]
fn an_open_unity_is_asked_nothing_until_it_is_opened_again() {
    let mut r = Reopen::new("open", true, false);
    r.press();
    assert_eq!(unitys(), Some(Server::Production), "turned at the press");
    assert!(matches!(r.h.state.session(&r.path), orbiters_projects::editor::Session::Closing { pid: 10, .. }), "asked to close, never ended");
    r.see(Some(10));
    assert!(r.waits() && r.quiet());
    assert_eq!(stage_of(r.h.state.flow.as_ref(), Instant::now()), Stage::OtherServer, "said as such meanwhile");
    r.see(None);
    r.goes_on_once();
}

/// Unity closed: no detour.
#[test]
fn a_closed_unity_needs_no_closing() {
    let mut r = Reopen::new("closed", false, false);
    assert!(!r.h.state.unity_must_close());
    let ctx = r.h.ctx.clone();
    r.h.state.fixture = false;
    r.h.state.switch_unity(&ctx);
    r.h.state.fixture = true;
    r.goes_on_once();
    assert_eq!(unitys(), Some(Server::Production));
}

/// Closed and opened again by the person between two looks: another Unity, which read the switch. Not on a Mac, where the
/// switch was not turned yet.
#[test]
fn a_unity_opened_again_by_the_person_goes_on() {
    let mut r = Reopen::new("reopened", true, false);
    r.press();
    r.see(Some(11));
    r.goes_on_once();
    drop(r);
    let mut r = Reopen::new("reopened-mac", true, true);
    r.press();
    assert_eq!(unitys(), Some(Server::Development), "not turned over an open Unity");
    r.see(Some(11));
    assert!(r.quiet());
    r.press();
    r.see(None);
    r.goes_on_once();
}

/// Cancelled: in the dialog, in Unity's save question, by the project leaving the list, and while the work already runs.
#[test]
fn a_reopening_given_up_asks_nothing() {
    use orbiters_projects::editor::Event;
    let mut r = Reopen::new("cancelled", true, false);
    r.press();
    r.h.press("setup-cancel");
    assert!(!r.waits());
    r.see(None);
    r.see(Some(11));
    assert!(r.quiet(), "cancelled in the dialog");
    drop(r);

    let mut r = Reopen::new("kept-open", true, false);
    r.press();
    let stayed = r.h.state.session(&r.path).next(Event::Stayed);
    r.h.state.sessions.insert(r.path.clone(), (stayed, None));
    r.look();
    assert!(!r.waits(), "kept open at its save question");
    r.see(None);
    assert!(r.quiet());
    drop(r);

    let mut r = Reopen::new("removed", true, false);
    r.press();
    let path = r.path.clone();
    r.h.state.scan.projects.retain(|p| p.path != path);
    r.see(None);
    assert!(r.h.state.flow.is_none() && r.quiet(), "the project left the list");
    drop(r);

    let mut r = Reopen::new("late", true, false);
    r.press();
    r.h.press("setup-cancel");
    let f = r.h.state.flow.as_ref().unwrap();
    let asked = super::add_n4n0::ask_unless(&f.unity.given_up, f.project.clone(), f.avatar.clone(), None, Server::Production);
    assert!(matches!(asked, Ok(Outcome::Picked(None))), "cancelled while the work ran");
    assert_eq!(r.requests(), 0);
}

/// Never closed, or not to be asked: waited for, nothing sent, nothing ended.
#[test]
fn a_unity_never_opened_again_is_only_waited_for() {
    let mut r = Reopen::new("never", true, false);
    r.press();
    for _ in 0..50 {
        r.see(Some(10));
    }
    assert!(r.waits() && r.quiet());
    // Its window was not found: the person closes it, and it goes on then.
    r.h.state.close_by_hand();
    r.h.state.sessions.insert(r.path.clone(), (orbiters_projects::editor::Session::Open { pid: 10 }, None));
    r.look();
    r.h.frames(2);
    assert!(r.waits() && r.quiet(), "still watched for");
    r.see(None);
    r.goes_on_once();
}

/// Toolkit 0.5.32 and later turns the switch in Unity's own window: a Unity open with it is asked straight away, nothing is closed
/// and nothing turned from outside, on a Mac as on Windows. An older or unreadable one, or a closed Unity: as before.
#[test]
fn an_open_unity_that_turns_its_server_itself_is_asked_there() {
    use orbiters_projects::unity6::authority;
    let _one = one_switch();
    let (temp, project, avatar) = made_up("there");
    let toolkit = project.path.join("Packages/orbiters.toolkit");
    std::fs::create_dir_all(&toolkit).unwrap();
    let requests = || std::fs::read_dir(project.path.join("UserSettings/Orbiters/SetupRequests")).into_iter().flatten().count();
    orbiters_projects::unity_server::switch(Server::Development).unwrap();
    let ask = |open: bool, package: &str| {
        std::fs::write(toolkit.join("package.json"), package).unwrap();
        let leave = authority::upload(&orbiters_projects::data_dir(), &project.path).unwrap();
        super::add_n4n0::ask_with(open, project.clone(), avatar.clone(), None, Server::Production, leave, false).unwrap()
    };
    for (open, package) in [(true, r#"{"version":"0.5.31"}"#), (true, "{ half"), (false, r#"{"version":"0.5.32"}"#)] {
        let flow = ask(open, package);
        assert_eq!(stage_of(Some(&flow), Instant::now()), Stage::OtherServer, "{open} {package}");
        assert_eq!((flow.unity.itself, requests()), (false, 0), "{open} {package}");
    }
    let flow = ask(true, r#"{"version":"0.5.32"}"#);
    assert_eq!(stage_of(Some(&flow), Instant::now()), Stage::Confirm);
    assert!(flow.unity.itself && flow.unity.front, "said, and Unity brought forward");
    assert_eq!((requests(), unitys()), (1, Some(Server::Development)), "asked once, the switch left to Unity");
    ask(true, r#"{"version":"0.5.32"}"#);
    assert_eq!(requests(), 1, "pressed again: still one");
    std::fs::remove_dir_all(&temp).unwrap();
}

fn refused(message: &str, reason: Option<&str>, unity: Option<&str>) -> orbiters_projects::setup::ResultFile {
    let result = serde_json::json!({"schema":1,"id":"","status":"failed","message":message,"finishedUtc":"","reason":reason,"unityServer":unity});
    serde_json::from_value(result).unwrap()
}

/// Such a Unity still on the other server says so with a reason: shown on that request, with the press that asks again. Nothing
/// is sent by itself, nothing closed; with Unity closed meanwhile, the way is the one of a closed Unity.
#[test]
fn a_refusal_for_the_other_server_is_shown_and_never_sent_again_by_itself() {
    let mut r = Reopen::new("refused-there", true, true);
    let f = r.h.state.flow.as_mut().unwrap();
    f.unity.other = None;
    f.sent = orbiters_projects::setup::request(f.avatar.clone(), 29, Server::Production.api(), "0").ok();
    f.result = Some(refused("said in Unity's words", Some("other-server"), Some(Server::Development.api())));
    assert_eq!((stage_of(Some(f), Instant::now()), f.other_server()), (Stage::OtherServer, Some(Server::Development)));
    f.result = Some(refused("", Some("other-server"), Some("not an address")));
    assert_eq!(f.other_server(), Some(Server::Development), "the other one than was asked for");
    for _ in 0..20 {
        r.see(Some(10));
    }
    assert!(r.quiet(), "no request by itself");
    assert!(r.h.state.unity_asks_itself());
    r.press();
    assert!(matches!(r.h.state.session(&r.path), orbiters_projects::editor::Session::Open { pid: 10 }), "not closed");
    assert_eq!(unitys(), Some(Server::Development), "not turned from outside");
    r.see(None);
    assert!(!r.h.state.unity_asks_itself() && r.quiet());
    let ctx = r.h.ctx.clone();
    r.h.state.fixture = false;
    r.h.state.switch_unity(&ctx);
    r.h.state.fixture = true;
    r.goes_on_once();
    // A reason not known here is only its message.
    let f = r.h.state.flow.as_mut().unwrap();
    f.result = Some(refused("The avatar is not in the project any more.", Some("another"), None));
    assert_eq!(stage_of(Some(f), Instant::now()), Stage::Failed);
}

/// Toolkit updated on disk while Unity was open, not loaded: the request sent there is refused the old way. That leads to closing
/// Unity and opening it again, not to asking the same Unity once more.
#[test]
fn a_toolkit_installed_and_not_loaded_leads_to_opening_unity_again() {
    let mut r = Reopen::new("not-loaded", true, false);
    let toolkit = r.path.join("Packages/orbiters.toolkit");
    std::fs::create_dir_all(&toolkit).unwrap();
    std::fs::write(toolkit.join("package.json"), r#"{"version":"0.5.32"}"#).unwrap();
    assert!(orbiters_projects::unity_server::switches_itself(&r.path), "by what is installed");
    let f = r.h.state.flow.as_mut().unwrap();
    f.unity.other = None;
    f.unity.itself = true;
    f.result = Some(refused("Orbiters - N4N0 uses the production server but Unity's Orbiters tools use the development one: switch them to production (Orbiters settings) and ask again.", None, None));
    r.h.state.note_refusal();
    assert!(!orbiters_projects::unity_server::switches_itself(&r.path), "that Unity is not asked again");
    assert!(!r.h.state.unity_asks_itself());
    r.press();
    assert!(matches!(r.h.state.session(&r.path), orbiters_projects::editor::Session::Closing { pid: 10, .. }));
    r.see(None);
    r.goes_on_once();
}

/// A question answered in Unity and still asked, N4N0 on the avatar by the person's own hand: the dialog ends with what they say,
/// or asks anew, and leaves Unity nothing of the old request (Toolkit would come to no later one).
#[test]
fn a_question_that_stays_open_in_unity_does_not_keep_the_dialog() {
    use orbiters_projects::setup;
    for way in ["setup-done-there", "setup-ask-again"] {
        let (temp, project, avatar) = made_up(way);
        let (dir, library) = (project.path.join("UserSettings/Orbiters/SetupRequests"), project.path.join("Library/OrbitersMyAvatar"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&library).unwrap();
        let mut sent = setup::request(avatar.clone(), 29, Server::Production.api(), "0").unwrap();
        sent.created_utc = "2026-12-02T21:25:40Z".into();
        std::fs::write(dir.join(format!("{}.json", sent.id)), serde_json::to_vec(&sent).unwrap()).unwrap();
        std::fs::write(dir.join(format!("{}.state.json", sent.id)), r#"{"at":0,"job":"t","installed":[]}"#).unwrap();
        let job = serde_json::json!({"jobs": [{"avatar": "a", "avatarName": avatar.name, "scenePath": avatar.scene, "assetId": 29, "version": "1.0.41", "stage": "preview",
            "waiting": "conflicts", "questionSummary": "Replace it?", "updatedAt": 639_318_816_000_000_000i64}]});
        std::fs::write(library.join("gallery-jobs.json"), job.to_string()).unwrap();
        let mut h = Harness::new("projects-setup-asks");
        let f = h.state.flow.as_mut().unwrap();
        f.progress = Some(setup::progress(&project.path, &sent).unwrap());
        (f.project, f.avatar, f.request, f.sent) = (project.clone(), avatar, Some(sent.id.clone()), Some(sent.clone()));
        h.frames(3);
        h.press(way);
        assert!(h.state.error.is_none(), "{way}: {:?}", h.state.error);
        let left: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        let f = h.state.flow.as_ref().unwrap();
        if way == "setup-done-there" {
            assert_eq!((stage_of(Some(f), Instant::now()), left.len()), (Stage::Reached, 0), "{left:?}");
            // A look begun before the press ends after it: it changes nothing any more.
            let (id, before) = (sent.id.clone(), setup::Progress::Working { step: None, asks: None, held: true });
            h.state.result_job = Job::spawn(&h.ctx, move || Ok((id, before, false)));
            for _ in 0..200 {
                h.frames(1);
                if !h.state.result_job.running() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            h.frames(2);
            assert_eq!(stage_of(h.state.flow.as_ref(), Instant::now()), Stage::Reached);
        } else {
            let new = f.sent.as_ref().unwrap();
            assert!(new.id != sent.id && left == [format!("{}.json", new.id)], "{left:?}");
        }
        std::fs::remove_dir_all(&temp).unwrap();
    }
}
