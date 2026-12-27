//! The app's side against a caller that presents what it was not given, asks when it may not, or goes away. No VRChat, no
//! account, no server: the VRChats, their logs and their OSC are made up here, and nothing of this computer is looked at.

use super::outside::{Library, Outside, Spawn, Spawned};
use super::permit::{Live, Permit, TakingBack};
use super::session::{quit_command, vrchat_refusal};
use crate::controller::launcher::MacMachine;
use crate::controller::paced_publish::Job;
use crate::controller::paced_publish;
use crate::controller::through::{Leave, Through};
use orbiters_core::handoff::Handoff;
use orbiters_core::osc::Latest;
use orbiters_core::world_feedback::Origin;
use orbiters_n4n0_core::feedback::FeedbackAsk;
use super::*;
use crate::controller::launcher::Machine;
use crate::roster::{Driver, VrchatRun};
use orbiters_booster::vrchat::Identity;
use orbiters_core::settings::{Photo3dLength, PictureMode, Settings};
use orbiters_core::vrchat_api::Error as VrchatError;
use std::io::{Read, Write};

pub(super) const WORLD: &str = "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b";
/// The process of the game a test has.
pub(super) const PID: u32 = 41;
pub(super) const USR: &str = "usr_11111111-2222-4333-8444-555555555555";

pub(super) fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("orbiters-addon-host-{name}-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The VRChats the app sees: made up.
pub(super) struct Seen {
    logs: PathBuf,
    pub running: Mutex<Vec<(u32, u64)>>,
}

impl Eyes for Seen {
    fn starts(&self) -> Vec<(u32, u64)> {
        self.running.lock().unwrap().clone()
    }

    fn identity(&self, pid: u32) -> Identity {
        self.running.lock().unwrap().iter().find(|(p, _)| *p == pid).map_or(Identity::Gone, |(_, born)| Identity::Running(*born))
    }

    fn logs(&self) -> Option<PathBuf> {
        Some(self.logs.clone())
    }

    /// A log made now has been there long enough.
    fn now_s(&self) -> u64 {
        now() + 30
    }
}

pub(super) fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::SystemTime::UNIX_EPOCH).unwrap().as_secs()
}

/// Starts nothing, and says what it was asked to start.
#[derive(Default)]
pub(super) struct Pretend {
    pub started: Mutex<Vec<Vec<String>>>,
    fails: AtomicBool,
    /// Where this computer is a Mac.
    pub mac: std::sync::OnceLock<MacMachine>,
    /// The session of Home's whose picture is lost.
    pub lost: Mutex<Option<String>>,
}

impl Machine for Pretend {
    fn running(&self) -> Vec<(u32, bool)> {
        Vec::new()
    }
    fn installed(&self) -> bool {
        true
    }
    fn as_mac(&self) -> Option<&MacMachine> {
        self.mac.get()
    }
    fn picture_lost(&self) -> Option<String> {
        self.lost.lock().unwrap().clone()
    }
    fn start(&self, args: &[String]) -> Result<(), String> {
        self.started.lock().unwrap().push(args.to_vec());
        if self.fails.load(Ordering::Relaxed) {
            Err("no".into())
        } else {
            Ok(())
        }
    }
}

/// What is done outside, as the app does it ([`outside::Real`]), to sinks of a test's own: VRChat's API answers from a fake
/// transport, Orbiters is a stand-in server, VRChat's input a socket, the worker and the launcher keep what they were told.
/// What is done here and now is done while the permit it was let by is held: nothing taken away meanwhile is.
#[derive(Default)]
pub(super) struct Watched {
    pub calls: Mutex<Vec<&'static str>>,
    core: Mutex<Weak<Core>>,
    /// What was shared, with the leave it takes, where there is no stand-in Orbiters.
    pub shared: Mutex<Vec<(Through, Vec<PathBuf>, bool)>>,
    /// The stand-in Orbiters, when there is one.
    pub orbiters: Mutex<Option<orbiters_core::account::Api>>,
    /// What a test does between a request's being let and its going.
    pub at_send: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl Watched {
    fn note(&self, call: &'static str) {
        self.calls.lock().unwrap().push(call);
    }

    /// Done under a permit that is held.
    fn under(&self, call: &'static str) {
        self.note(call);
        let core = self.core.lock().unwrap().upgrade().expect("a host");
        assert!(core.gate.try_write().is_none(), "{call}: done after its permit was given back");
    }

    pub(super) fn times(&self, call: &str) -> usize {
        self.calls.lock().unwrap().iter().filter(|c| **c == call).count()
    }

    pub(super) fn of(&self, core: &Arc<Core>) {
        *self.core.lock().unwrap() = Arc::downgrade(core);
    }
}

impl Outside for Watched {
    fn make_instance(&self, handoff: Handoff, ctl: &Shared, account: &str, world: &str, region: &str) -> anyhow::Result<String> {
        let hook = self.at_send.lock().unwrap().clone();
        if let Some(hook) = hook {
            hook();
        }
        self.note("make_instance");
        outside::Real.make_instance(handoff, ctl, account, world, region)
    }
    fn quit(&self, handoff: Handoff, _program: &Path, _args: &[String]) -> Result<(), Refusal> {
        handoff.at_wire();
        handoff.now().map_err(|_| Refusal::GameGone)?;
        self.note("quit");
        Ok(())
    }
    fn reserve(&self, _permit: &Permit, _mac: &MacMachine, _own: Option<u64>) -> Result<u64, crate::controller::obelisk_cli::Refused> {
        self.under("reserve");
        Ok(1)
    }
    fn spawn(&self, permit: &Permit, how: Spawn, args: &[String]) -> Result<Spawned, Refusal> {
        self.under("spawn");
        outside::Real.spawn(permit, how, args)
    }
    fn bind(&self, permit: &Permit, ctl: &Shared, mark: SideMark) {
        self.under("bind");
        outside::Real.bind(permit, ctl, mark);
    }
    fn lend(&self, permit: &Permit, ctl: &Shared, mark: &SideMark, values: Latest, camera: Option<bool>, lasts: Duration) -> Option<u64> {
        self.under("lend");
        outside::Real.lend(permit, ctl, mark, values, camera, lasts)
    }
    fn place(&self, permit: &Permit, ctl: &Shared, game: &Live, pose: [f32; 6]) -> bool {
        self.under("place");
        outside::Real.place(permit, ctl, game, pose)
    }
    // (The switch itself reads the other environment's account of this computer: that it would be made is all.)
    fn environment(&self, permit: &Permit, _ctl: &Shared, _development: bool) {
        self.under("environment");
        assert!(permit.end_acting().is_some(), "who is signed in is held until it is switched");
    }
    fn publish(&self, permit: &Permit, pacer: &Arc<Pacer>, job: Job) {
        self.under("publish");
        outside::Real.publish(permit, pacer, job);
    }
    fn delete(&self, permit: &Permit, ctl: &Shared, dir: &Path, everything: bool) -> anyhow::Result<u64> {
        self.under("delete");
        outside::Real.delete(permit, ctl, dir, everything)
    }
    fn label(&self, permit: &Permit, ctl: &Shared, origin: Origin, number: u64, ask: FeedbackAsk) -> bool {
        self.under("label");
        outside::Real.label(permit, ctl, origin, number, ask)
    }
    fn refresh(&self, permit: &Permit, ctl: &Shared, world: &str) {
        self.under("refresh");
        outside::Real.refresh(permit, ctl, world);
    }
    fn share(&self, permit: &Permit, ctl: &Shared, to: Through, world: String, name: String, paths: Vec<PathBuf>, hashes: Vec<String>, capture: bool) -> anyhow::Result<u64> {
        self.under("share");
        // No test sends to the Orbiters there is: to a stand-in, or nowhere.
        let Some(api) = self.orbiters.lock().unwrap().clone() else {
            self.shared.lock().unwrap().push((to, paths, capture));
            return Ok(77);
        };
        let to = to.at(api);
        outside::Real.share(permit, ctl, to, world, name, paths, hashes, capture)
    }
    fn projects(&self, permit: &Permit, ctl: &Shared) {
        self.under("projects");
        outside::Real.projects(permit, ctl);
    }
    fn stop_recording(&self, back: &TakingBack, ctl: &Shared, serial: u64) {
        self.note("stop_recording");
        outside::Real.stop_recording(back, ctl, serial);
    }
    fn unreserve(&self, _back: &TakingBack, _mac: &MacMachine, _token: u64) {
        self.note("unreserve");
    }
    fn return_camera(&self, back: &TakingBack, ctl: &Shared, loan: u64) {
        self.note("return_camera");
        outside::Real.return_camera(back, ctl, loan);
    }
    fn unlabel(&self, back: &TakingBack, ctl: &Shared, keep: &dyn Fn(u64, u64) -> bool) {
        outside::Real.unlabel(back, ctl, keep);
    }
}

/// A person's library, made up.
#[derive(Default)]
pub(super) struct Shelf {
    pub worlds: Mutex<Vec<crate::worlds::VisitedWorld>>,
    /// The worlds their Unity projects make.
    pub projects: Mutex<Vec<String>>,
    pub card_needs: AtomicBool,
}

impl Shelf {
    /// A world with these captures and VRChat pictures of it.
    pub(super) fn world(&self, sessions: &[PathBuf], pictures: &[PathBuf]) {
        let session = |dir: &PathBuf| orbiters_core::bundle::SessionSummary { dir: dir.clone(), manifest: Default::default(), has_thumbnail: false, size_bytes: 0, capture_bytes: 0, trimmed: false, picture: None, modified: 0, reconstruction: None, damaged: None };
        let shot = |path: &PathBuf| orbiters_core::visited::Shot { path: path.clone(), size: 0, info: Default::default(), sha256: None, clean_sha256: None };
        *self.worlds.lock().unwrap() =
            vec![crate::worlds::VisitedWorld { id: WORLD.into(), name: "A World".into(), last: 1, visits: 1, shots: pictures.iter().map(shot).collect(), layers: Default::default(), sessions: sessions.iter().map(session).collect() }];
        *self.projects.lock().unwrap() = vec![WORLD.into()];
    }
}

impl Library for Shelf {
    fn world(&self, _ctl: &Shared, world: &str) -> Option<crate::worlds::VisitedWorld> {
        self.worlds.lock().unwrap().iter().find(|w| w.id == world).cloned()
    }
    fn is_projects_world(&self, world: &str) -> bool {
        self.projects.lock().unwrap().iter().any(|w| w == world)
    }
    fn entry(&self, _server: orbiters_core::account::Server, dir: &Path) -> Option<crate::controller::shares::Entry> {
        let mut entry = crate::controller::shares::remote_entry(Default::default());
        entry.remote = None;
        entry.world_id = WORLD.into();
        entry.local = Some(crate::controller::shares::Local::Session(dir.into()));
        Some(entry)
    }
    fn published(&self, _server: orbiters_core::account::Server, _dir: &Path) -> Option<PublishSeen> {
        None
    }
    fn hash_of(&self, path: &Path) -> Option<String> {
        orbiters_core::visited::sha256_file(path).ok()
    }
    fn result_of(&self, dir: &Path) -> String {
        std::fs::read_to_string(dir.join("result.txt")).unwrap_or_default()
    }
    fn card_needs(&self, _dir: &Path) -> bool {
        self.card_needs.load(Ordering::Relaxed)
    }
    fn visits(&self) -> orbiters_core::visited::History {
        Default::default()
    }
    fn other_account(&self, _server: orbiters_core::account::Server) -> bool {
        false
    }
}

pub(super) struct Bench {
    pub dir: PathBuf,
    pub ctl: Shared,
    pub core: Arc<Core>,
    pub eyes: Arc<Seen>,
    pub machine: Arc<Pretend>,
    pub outside: Arc<Watched>,
    pub shelf: Arc<Shelf>,
    /// What was asked of VRChat's API: method and address.
    pub vrchat: Arc<Mutex<Vec<(String, String)>>>,
    /// The pictures the queue sent, each after it had leave.
    pub published: Arc<Mutex<Vec<PathBuf>>>,
}

impl Drop for Bench {
    fn drop(&mut self) {
        // What it had running ends with it.
        self.ctl.update(|s| s.capture.state = CaptureState::Idle);
        self.ctl.quitting.store(true, Ordering::Relaxed);
        let osc = self.ctl.osc.lock().unwrap().take();
        drop(osc);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub(super) fn bench(name: &str) -> Bench {
    let dir = folder(name);
    for sub in ["captures", "logs", "config"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
    }
    let ctl = Controller::new(Settings { sessions_dir: dir.join("captures"), ..Default::default() });
    ctl.world_feedback.lock().unwrap().queue_in(dir.join("queue.json"));
    // No worker runs: what it would be told is kept.
    *ctl.test_commands.lock().unwrap() = Some(Vec::new());
    let machine = Arc::new(Pretend::default());
    ctl.launcher_machine(machine.clone());
    let eyes = Arc::new(Seen { logs: dir.join("logs"), running: Mutex::default() });
    let (outside, shelf, published) = (Arc::new(Watched::default()), Arc::new(Shelf::default()), Arc::<Mutex<Vec<PathBuf>>>::default());
    let core = Core::for_test_with(&ctl, "a", eyes.clone(), outside.clone(), shelf.clone(), sends(&published, &outside), Some(&dir.join("config")));
    outside.of(&core);
    ctl.sides.set_roster(Vec::new());
    // VRChat's API is a made-up one, its account signed in in the app.
    let made = serde_json::json!({ "instanceId": "1~private(usr_test)~region(eu)", "worldId": WORLD });
    let server = orbiters_core::account::Server::current();
    ctl.update(|s| {
        s.account.state = crate::state::AccountState::SignedIn { username: "a".into() };
        s.account.development = server == orbiters_core::account::Server::Development;
    });
    let (_, vrchat) = ctl.test_vrchat_here(vec![(200, made); 8]);
    Bench { dir, ctl, core, eyes, machine, outside, shelf, vrchat, published }
}

/// A queue that shares through a stand-in Orbiters (none: nothing): each request with leave taken as it goes, as a share's are.
pub(super) fn sends(published: &Arc<Mutex<Vec<PathBuf>>>, outside: &Arc<Watched>) -> Arc<Pacer> {
    let (published, outside) = (published.clone(), outside.clone());
    Pacer::new(
        Arc::new(move |job: &Job, request, _| {
            let Some(api) = outside.orbiters.lock().unwrap().clone() else {
                // Nothing to send with: that it may go is all.
                let _leave = (job.leave)().map_err(|_| paced_publish::over())?;
                published.lock().unwrap().push(job.dir.clone());
                let item = orbiters_core::shares::Item { id: 1, public: request.public, ..Default::default() };
                return Ok(orbiters_core::shares::Shared::Item { explorer: None, item });
            };
            let (send, undo) = (job.leave.clone(), job.undo.clone());
            let leave = Leave::Asked { send: Arc::new(move || send().map_err(|_| paced_publish::over())), undo: Arc::new(move || undo().map_err(|_| paced_publish::over())), wire: job.wire.clone() };
            let item = Through::new(api, "token".into(), leave).set_capture_picture(1, b"jpeg".to_vec())?;
            published.lock().unwrap().push(job.dir.clone());
            Ok(orbiters_core::shares::Shared::Item { explorer: None, item })
        }),
        Arc::new(|| {}),
    )
}

pub(super) fn run(pid: u32, profile: u32, osc_in: u16, driver: Driver) -> VrchatRun {
    VrchatRun { pid, started_ns: orbiters_booster::vrchat::BornNs::of_ns(now() * 1_000_000_000), profile, profile_known: true, log: None, osc_in, query: None, account: None, account_sure: true, log_sure: true, signed_out: false, one_profile: true, world: None, travels: Default::default(), desktop: Some(true), camera: None, driver }
}

pub(super) fn beside(profile: u32) -> Start {
    Start { seat: Seat::Beside { profile, vr: false }, to: To::Home, width: 1280, height: 720 }
}

impl Bench {
    /// Another run of the app, with what the last one kept.
    pub(super) fn another_run(&self) -> Arc<Core> {
        let core = Core::new(Arc::downgrade(&self.ctl), self.eyes.clone(), self.outside.clone(), self.shelf.clone(), sends(&self.published, &self.outside), Some(&self.dir.join("config")));
        self.outside.of(&core);
        core
    }

    /// The VRChat `pid` goes to another instance, as its log says.
    pub(super) fn goes_to(&self, pid: u32, instance: &str) {
        let path = self.dir.join("logs").join(format!("output_log_{pid}.txt"));
        let stamp = "2026.11.23 10:05:00 Debug      -  ";
        let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
        for line in [format!("[Behaviour] Joining {WORLD}:{instance}"), "[Behaviour] Joining or Creating Room: A World".into(), "[Behaviour] Initialized PlayerAPI \"Someone\" is local".into()] {
            writeln!(file, "{stamp}{line}").unwrap();
        }
    }

    /// What a VRChat started with `args` writes first, and then `lines`.
    pub(super) fn log(&self, name: &str, args: &[String], lines: &[String]) -> PathBuf {
        let path = self.dir.join("logs").join(format!("output_log_{name}.txt"));
        let stamp = "2026.11.23 10:00:00 Debug      -  ";
        let mut text = format!("{stamp}Launching with args: {}\n", args.len() + 1);
        for arg in std::iter::once("VRChat.exe".to_string()).chain(args.iter().cloned()) {
            text += &format!("{stamp}Arg: {arg}\n");
        }
        for line in lines {
            text += &format!("{stamp}{line}\n");
        }
        std::fs::write(&path, text).unwrap();
        path
    }

    /// A VRChat the app started comes up as `pid`: what it writes says where it is, who is signed in, and its OSC service.
    pub(super) fn comes_up(&self, pid: u32, query: u16) {
        let args = self.machine.started.lock().unwrap().last().unwrap().clone();
        self.eyes.running.lock().unwrap().push((pid, now()));
        self.log(
            &format!("{pid}"),
            &args,
            &[
                format!("[Authentication - x] Preforming post login checks for Someone ({USR})"),
                format!("Advertising Service VRChat-Client-X of type OSCQuery on {query}"),
                format!("[Behaviour] Joining {WORLD}:1~private({USR})~region(eu)"),
                "[Behaviour] Joining or Creating Room: A World".into(),
                "[Behaviour] Initialized PlayerAPI \"Someone\" is local".into(),
            ],
        );
        for game in &mut self.core.inner.lock().unwrap().games {
            game.look_again();
        }
    }

    /// VRChat `pid` runs on the default profile and writes `log`: what the roster has of it. It started once, so the list of what
    /// runs and the roster say the same time (the clock asked for each, a second may pass between them: another process).
    pub(super) fn runs_as_main(&self, pid: u32, log: PathBuf) -> VrchatRun {
        let run = VrchatRun { log: Some(log), ..run(pid, 0, 9000, Driver::Person) };
        self.eyes.running.lock().unwrap().push((pid, run.started_ns.seconds()));
        run
    }

    /// A side VRChat of `session`'s, up.
    pub(super) fn game(&self, session: &Session, profile: u32, pid: u32, query: u16) -> GameHandle {
        let handle = session.start_game(None, &beside(profile)).unwrap();
        self.comes_up(pid, query);
        assert_eq!(session.game(&handle).unwrap().pid, Some(pid), "found by its own log");
        self.ctl.sides.set_roster(self.ctl.sides.roster().into_iter().chain([run(pid, profile, 9000, Driver::Person)]).collect());
        handle
    }

    /// The worker began writing recording `serial`.
    pub(super) fn worker_started(&self, serial: u64, name: &str) -> PathBuf {
        let dir = self.dir.join("captures").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        self.ctl.recording_worker_number.store(serial, Ordering::Release);
        // Its answer to the last start it was sent of that recording (one of the person's: to a start of theirs).
        let core = self.ctl.addon_host.lock().unwrap().clone().expect("a host");
        let segment = core.inner.lock().unwrap().captures.iter().find(|c| c.serial == serial).and_then(|c| c.segments.last().copied()).unwrap_or(1000 + serial);
        self.ctl.on_worker_event(crate::controller::WorkerEvent::Started { session_dir: dir.clone(), source: "x".into(), segment });
        dir
    }

    /// A picture the app accepted for `session` as recording `serial`, nothing of it written yet.
    pub(super) fn accepted(&self, session: &Session, serial: u64) -> CaptureHandle {
        let mut inner = self.core.inner.lock().unwrap();
        let (epoch, handle) = (inner.epoch, CaptureHandle::issue());
        let member = self.ctl.member_key_of(epoch).unwrap();
        let new = Capture { handle: handle.clone(), session: session.id(), epoch, member, serial, recording: format!("r{serial}"), game: None, segments: vec![serial], world: Some((WORLD.into(), "A World".into())), dirs: Vec::new(), left: false };
        inner.captures.push(new);
        self.ctl.capture_serial.store(serial, Ordering::Release);
        self.ctl.addon_recording.store(serial, Ordering::Release);
        self.ctl.update(|s| s.capture.state = CaptureState::Starting);
        handle
    }

    /// The recording accepted as `serial` is of that game's, its camera lent for it.
    pub(super) fn records(&self, game: &GameHandle, serial: u64) {
        if let Some(c) = self.core.inner.lock().unwrap().captures.iter_mut().find(|c| c.serial == serial) {
            c.game = Some(game.clone());
        }
        self.lend_for(game, Some(serial));
    }

    pub(super) fn lend_for(&self, game: &GameHandle, serial: Option<u64>) {
        let mark = self.ctl.sides.marks().into_iter().find(|m| m.pid == Some(PID)).expect("its game is up");
        let id = self.ctl.lend_camera(&mark, Default::default(), Some(true), Duration::from_secs(100)).expect("not lent");
        self.core.inner.lock().unwrap().loan = Some(Loan { id, game: game.clone(), followed: true, serial });
    }

    pub(super) fn give_back(&self) {
        if let Some(loan) = self.core.inner.lock().unwrap().loan.take() {
            self.ctl.return_camera(loan.id);
        }
    }

    pub(super) fn idle(&self) {
        self.ctl.update(|s| s.capture.state = CaptureState::Idle);
    }
}

/// A VRChat's OSCQuery service, saying its camera is open: its port.
pub(super) fn oscquery() -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            // Each on its own: one that says nothing keeps nobody waiting.
            std::thread::spawn(move || {
                let mut stream = stream;
                let mut head = [0u8; 2048];
                let n = stream.read(&mut head).unwrap_or(0);
                let body = if String::from_utf8_lossy(&head[..n]).starts_with("GET /usercamera/Pose") {
                    r#"{"FULL_PATH":"/usercamera/Pose","TYPE":"ffffff","VALUE":[1.0,2.0,3.0,0.0,0.0,0.0]}"#
                } else if String::from_utf8_lossy(&head[..n]).starts_with("GET /usercamera") {
                    r#"{"FULL_PATH":"/usercamera","CONTENTS":{"Mode":{"FULL_PATH":"/usercamera/Mode","TYPE":"i","VALUE":[2]}}}"#
                } else {
                    r#"{"FULL_PATH":"/avatar","CONTENTS":{}}"#
                };
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    port
}

// ---- every request there is, with a handle it was not given ----

/// What a caller presents.
#[derive(Clone)]
pub(super) struct Presents {
    pub game: GameHandle,
    pub lease: LeaseHandle,
    pub instance: InstanceHandle,
    pub capture: CaptureHandle,
    pub media: MediaHandle,
}

impl Presents {
    fn forged() -> Self {
        Self { game: GameHandle::issue(), lease: LeaseHandle::issue(), instance: InstanceHandle::issue(), capture: CaptureHandle::issue(), media: MediaHandle::issue() }
    }
}

/// How a request answers when nothing it names is the caller's.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// It names something: refused.
    Named,
    /// It names nothing: whatever it answers, nothing of anybody's is touched, and nothing is done.
    Plain,
    /// It names nothing and would reach outside: refused without the person's word.
    Asks,
}

type Ask = fn(&Session, &Presents) -> Result<(), Refusal>;

/// Every request of [`Host`], as a caller with nothing of its own makes it.
fn requests() -> Vec<(&'static str, Kind, Ask)> {
    use Kind::*;
    fn ok<T>(_: T) -> Result<(), Refusal> {
        Ok(())
    }
    vec![
        ("authority", Plain, |s, _| ok(s.authority())),
        ("state", Plain, |s, _| ok(s.state())),
        ("worlds", Plain, |s, _| s.worlds(&WorldQuery::Visited, 0).map(drop)),
        ("create_private_instance", Asks, |s, _| s.create_private_instance(WORLD, "eu").map(drop)),
        ("reserve_start", Named, |s, p| s.reserve_start(Some(&p.game)).map(drop)),
        ("abandon_start", Named, |s, p| s.abandon_start(&p.lease)),
        ("start_ready", Plain, |s, _| ok(s.start_ready())),
        ("start_game", Named, |s, p| s.start_game(Some(p.lease.clone()), &beside(7)).map(drop)),
        ("start_game", Named, |s, p| s.start_game(None, &Start { seat: Seat::Main { profile: 0, vr: false }, to: To::Made(p.instance.clone()), width: 1, height: 1 }).map(drop)),
        ("start_game", Named, |s, _| s.start_game(None, &Start { seat: Seat::Main { profile: 0, vr: false }, to: To::Home, width: 1, height: 1 }).map(drop)),
        ("start_game", Named, |s, _| s.start_game(None, &Start { seat: Seat::Beside { profile: 7, vr: false }, to: To::Own { world: WORLD.into(), instance: format!("1~private({USR})~region(eu)") }, width: 1, height: 1 }).map(drop)),
        ("resume_game", Named, |s, _| s.resume_game(7).map(drop)),
        ("game", Named, |s, p| s.game(&p.game).map(drop)),
        ("close_game", Named, |s, p| s.close_game(&p.game)),
        ("release_game", Named, |s, p| s.release_game(&p.game)),
        ("start_capture", Named, |s, p| s.start_capture(&p.game, Photo3dLength::Quick, PictureMode::World).map(drop)),
        ("stop_capture", Named, |s, p| s.stop_capture(&p.capture)),
        ("capture", Named, |s, p| s.capture(&p.capture).map(drop)),
        ("captures", Plain, |s, _| ok(s.captures())),
        ("camera", Named, |s, p| s.camera(&p.game).map(drop)),
        ("place_camera", Named, |s, p| s.place_camera(&p.game, [1.0; 6])),
        ("environment", Plain, |s, _| ok(s.environment())),
        ("set_environment", Asks, |s, _| s.set_environment(true)),
        ("publish", Named, |s, p| s.publish(&p.capture, true)),
        ("published", Named, |s, p| s.published(&p.capture).map(drop)),
        ("free_capture", Named, |s, p| s.free_capture(&p.capture, true).map(drop)),
        ("capture_size", Named, |s, p| s.capture_size(&p.capture).map(drop)),
        ("space", Plain, |s, _| ok(s.space())),
        ("labels", Plain, |s, _| s.labels(WORLD, false).map(drop)),
        ("label", Asks, |s, _| s.label(WORLD, "mirror", true, None)),
        ("world_media", Plain, |s, _| s.world_media(WORLD).map(drop)),
        ("share_media", Named, |s, p| s.share_media(std::slice::from_ref(&p.media))),
        ("share_media", Named, |s, _| s.share_media(&[])),
        ("projects_changed", Plain, |s, _| {
            s.projects_changed();
            Ok(())
        }),
    ]
}

/// Those that go to VRChat's API when they are let, end the session, or are the person's own key: called where they are not.
const APART: [&str; 3] = ["world_groups", "end", "pause_pressed"];

/// The table above is of every request of the trait, as its source has them: one added without its line here fails.
#[test]
fn every_request_of_the_host_is_in_the_table() {
    let source = include_str!("../../../../orbiters-addon/src/host.rs");
    let start = source.find("pub trait Host").unwrap();
    let body = &source[start..start + source[start..].find("\n}\n").or_else(|| source[start..].find("\r\n}\r\n")).unwrap()];
    let there: Vec<&str> = body.lines().filter_map(|l| l.trim().strip_prefix("fn ")).map(|l| &l[..l.find('(').unwrap()]).collect();
    assert!(there.len() > 25, "{there:?}");
    let asked: Vec<&str> = requests().iter().map(|(n, ..)| *n).chain(APART).collect();
    for name in &there {
        assert!(asked.contains(name), "{name} has no line in the table");
    }
    for name in &asked {
        assert!(there.contains(name), "{name} is no request any more");
    }
}

/// Everything anybody has of the app that a request could change.
fn everything(b: &Bench) -> String {
    let view = b.ctl.view();
    let inner = b.core.inner.lock().unwrap();
    let files: Vec<String> = walk(&b.dir.join("captures"));
    format!(
        "{:?} {:?} {:?} {:?} {:?} {:?} {} {} {:?} {:?} {} {} {:?} {:?} {:?} {:?} {} {} {} {} {:?}",
        b.ctl.sides.marks(),
        b.ctl.sides.main_pid(),
        b.ctl.sides.lent(),
        b.ctl.sides.chosen(),
        b.ctl.followed.lock().unwrap(),
        view.capture.state,
        b.ctl.recording_number(),
        view.settings.development,
        view.uploads.len(),
        b.ctl.world_feedback.lock().unwrap().queued(),
        view.projects_changed,
        b.machine.started.lock().unwrap().len(),
        inner.games.iter().map(|g| g.handle.clone()).collect::<Vec<_>>().len(),
        inner.leases.iter().map(|l| l.token).collect::<Vec<_>>(),
        inner.instances.len(),
        inner.captures.iter().filter(|c| c.serial > 0).map(|c| (c.serial, c.dirs.clone())).collect::<Vec<_>>(),
        inner.media.len(),
        inner.sessions.len(),
        b.core.pacer.busy(),
        b.ctl.camera_pose().is_some(),
        files,
    )
}

fn walk(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        out.push(e.path().display().to_string());
        out.extend(walk(&e.path()));
    }
    out.sort();
    out
}

/// A session with one of everything.
pub(super) fn rich(b: &Bench) -> (Session, Presents) {
    let a = b.core.open();
    let game = b.game(&a, 1, PID, oscquery());
    let capture = b.accepted(&a, 5);
    b.records(&game, 5);
    b.worker_started(5, "2026-11-23_10-00-00_Mine");
    b.idle();
    b.give_back();
    let presents = {
        let mut inner = b.core.inner.lock().unwrap();
        let epoch = inner.epoch;
        let p = Presents { game, capture, ..Presents::forged() };
        inner.leases.push(Lease { handle: p.lease.clone(), session: a.id(), epoch, token: 77, ends: Instant::now() + Duration::from_secs(600) });
        inner.instances.push(Instance { handle: p.instance.clone(), session: a.id(), epoch, world: WORLD.into(), instance: format!("1~private({USR})~region(eu)"), made: Instant::now() });
        inner.media.push(Media { handle: p.media.clone(), session: a.id(), epoch, world: WORLD.into(), world_name: "A World".into(), path: b.dir.join("captures").join("x.png"), capture: false });
        std::fs::write(b.dir.join("captures").join("x.png"), b"x").unwrap();
        b.shelf.world(&[], &[b.dir.join("captures").join("x.png")]);
        p
    };
    (a, presents)
}

/// A caller that presents no handle of its own, another session's, one of an earlier identity, or one it made up: nothing
/// happens, whatever the request.
#[test]
fn a_handle_that_is_not_the_caller_s_does_nothing_whatever_is_asked_with_it() {
    let b = bench("handles");
    let (a, theirs) = rich(&b);
    // (A world with something to share would have handles of it issued as it is listed.)
    b.shelf.worlds.lock().unwrap().clear();
    let ask_all = |session: &Session, presents: &Presents, who: &str| {
        for (name, kind, ask) in requests() {
            let before = everything(&b);
            let answer = ask(session, presents);
            match kind {
                Kind::Named => assert!(
                    matches!(answer, Err(Refusal::NotYours | Refusal::NotHere | Refusal::NotOffered | Refusal::SessionOver)),
                    "{who}: {name}: {answer:?}"
                ),
                Kind::Asks => assert!(matches!(answer, Err(Refusal::NeedsPermission(_) | Refusal::AskedPerson(_) | Refusal::NotOffered | Refusal::Vrchat(VrchatRefusal::SignedOut))), "{who}: {name}: {answer:?}"),
                Kind::Plain => assert!(matches!(answer, Ok(()) | Err(Refusal::NotOffered)), "{who}: {name}: {answer:?}"),
            }
            // (Its own to say, whoever it is: that its projects changed.)
            if name == "projects_changed" {
                b.ctl.update(|s| s.projects_changed -= 1);
            }
            assert_eq!(everything(&b), before, "{who}: {name} did something");
        }
    };
    // (a) No handle of its own, and (d) ones it made up. Made up ones are of every length a guess could be: 128 bits.
    let other = b.core.open();
    ask_all(&other, &Presents::forged(), "made up");
    ask_all(&a, &Presents::forged(), "made up, by a session that has its own");
    // (b) Another session's.
    ask_all(&other, &theirs, "another session's");
    // They are the owner's, all along.
    assert!(a.game(&theirs.game).is_ok() && a.capture(&theirs.capture).is_ok() && a.published(&theirs.capture).is_ok());
    // A session that ended has none.
    other.end();
    for (name, kind, ask) in requests() {
        if kind != Kind::Plain {
            assert!(matches!(ask(&other, &theirs), Err(Refusal::SessionOver)), "over: {name}");
        }
    }
    assert_eq!(other.state(), State::default());
    // (c) Those of an earlier identity: another member signs in and is granted; then the first again.
    b.ctl.sign_in_for_test("b");
    b.core.grant(true);
    assert!(b.ctl.sides.marks().is_empty(), "what the last identity had is taken back");
    ask_all(&a, &theirs, "another identity's");
    assert!(a.captures().is_empty(), "another member's pictures are not listed");
    b.ctl.sign_in_for_test("a");
    b.core.grant(true);
    for (name, _, ask) in requests().into_iter().filter(|r| r.1 == Kind::Named) {
        let before = everything(&b);
        assert!(ask(&a, &theirs).is_err(), "the same member again, another identity: {name}");
        assert_eq!(everything(&b), before, "the same member again: {name} did something");
    }
}

/// Without the account, the server's yes or the person's switch, nothing is done and nothing is read; what can be given back
/// or closed still can, by its own handle alone.
#[test]
fn nothing_is_done_or_read_without_the_account_the_grant_and_the_person_s_switch() {
    let b = bench("authority");
    let (a, own) = rich(&b);
    let refused = |why: &str| {
        for (name, kind, ask) in requests() {
            // Its own game and recording can be looked at and let go whatever was turned off; a lease too.
            if ["game", "release_game", "stop_capture", "abandon_start", "close_game"].contains(&name) {
                continue;
            }
            let before = everything(&b);
            let answer = ask(&a, &own);
            match kind {
                Kind::Plain => {}
                // (A start takes its lease back with it, refused or not: the second one's is nobody's.)
                _ => assert!(matches!(answer, Err(Refusal::NotAuthorised)) || name == "start_game" && answer == Err(Refusal::NotYours), "{why}: {name}: {answer:?}"),
            }
            if name != "start_game" {
                assert_eq!(everything(&b), before, "{why}: {name} did something");
            }
        }
        assert_eq!((a.state(), a.captures(), a.space(), a.world_groups()), (State::default(), vec![], vec![], Err(Refusal::NotAuthorised)), "{why}");
        assert!(b.machine.started.lock().unwrap().len() == 1, "{why}: nothing is started");
    };
    b.ctl.update(|s| s.settings.experimental.vrchat_bridge = false);
    refused("off in Settings");
    b.ctl.update(|s| s.settings.experimental.vrchat_bridge = true);
    b.core.grant(false);
    refused("the server says no");
    b.core.grant(true);
    assert!(a.state().games.is_some() && a.game(&own.game).is_ok());
    b.ctl.install_account(|rt| rt.account = None);
    assert_eq!(a.authority().epoch, None);
    refused("nobody");
}

/// The person's Pause in Settings refuses what has an effect, whoever asks; what lets go still can.
#[test]
fn the_person_s_pause_refuses_every_effect() {
    let b = bench("pause");
    let (a, own) = rich(&b);
    b.core.allow(Class::Instances);
    b.core.allow(Class::Publish);
    assert!(b.core.command(Command::Pause).is_some(), "the add-on is told too");
    for (name, answer) in [
        ("create_private_instance", a.create_private_instance(WORLD, "eu").err()),
        ("start_game", a.start_game(None, &beside(3)).err()),
        ("resume_game", a.resume_game(1).err()),
        ("start_capture", a.start_capture(&own.game, Photo3dLength::Quick, PictureMode::World).err()),
        ("place_camera", a.place_camera(&own.game, [1.0; 6]).err()),
        ("set_environment", a.set_environment(true).err()),
        ("publish", a.publish(&own.capture, true).err()),
        ("free_capture", a.free_capture(&own.capture, true).err()),
        ("label", a.label(WORLD, "mirror", true, None).err()),
        ("share_media", a.share_media(std::slice::from_ref(&own.media)).err()),
    ] {
        assert_eq!(answer, Some(Refusal::Paused), "{name}");
    }
    assert!(a.state().games.is_some(), "it may still be looked at");
    assert_eq!((a.stop_capture(&own.capture), a.release_game(&own.game)), (Ok(()), Ok(())));
    b.core.command(Command::Resume);
    assert!(a.start_game(None, &beside(3)).is_ok());
    // The person's Stop turns it off, whatever the add-on does with it.
    b.core.command(Command::Stop);
    assert!(!b.ctl.with_settings(|s| s.experimental.vrchat_bridge));
    assert_eq!(a.start_game(None, &beside(4)).err(), Some(Refusal::NotAuthorised));
}

// ---- Blocker 1: which pictures are the add-on's ----

/// Between the moment a picture is accepted and the worker's answer, the app still shows the last recording's folder (the
/// person's): no look at the app, however many, makes it the add-on's. The worker's own word does, for every folder of it.
#[test]
fn a_picture_is_the_add_on_s_from_the_worker_s_word_never_from_a_look() {
    let b = bench("receipt");
    let a = b.core.open();
    let persons = b.worker_started(1, "2026-11-23_09-00-00_Persons");
    b.idle();
    let game = b.game(&a, 1, PID, oscquery());
    let picture = b.accepted(&a, 2);
    for _ in 0..5 {
        a.state();
        b.core.tick();
        assert_eq!(a.capture(&picture).unwrap().dir, None, "nothing of it is written yet");
    }
    assert!(a.captures().is_empty());
    // The worker began: its folder, and the next one when the recording is split. No look came in between.
    b.records(&game, 2);
    let first = b.worker_started(2, "2026-11-23_09-01-00_A");
    let second = b.worker_started(2, "2026-11-23_09-01-30_B");
    b.idle();
    // Then the person records again.
    b.worker_started(3, "2026-11-23_09-02-00_Persons");
    let own: Vec<PathBuf> = a.captures().into_iter().map(|c| c.dir).collect();
    assert_eq!(own, [first.clone(), second.clone()], "both of it, and none of the person's");
    assert!(!own.contains(&persons));
    // Kept: another run of the app has them; another member has not; a folder of the same name elsewhere is not it.
    drop(a);
    let again = b.another_run();
    again.grant(true);
    let s = again.open();
    assert_eq!(s.captures().len(), 2);
    assert!(s.captures().iter().all(|c| s.published(&c.handle) == Ok(PublishSeen::None)));
    let elsewhere = b.dir.join("elsewhere");
    std::fs::create_dir_all(elsewhere.join("2026-11-23_09-01-00_A")).unwrap();
    b.ctl.update(|st| st.settings.sessions_dir = elsewhere.clone());
    assert!(s.captures().iter().all(|c| c.dir.starts_with(b.dir.join("captures"))), "in the library they were made in");
    b.ctl.sign_in_for_test("b");
    again.grant(true);
    assert!(s.captures().is_empty(), "another member's");
}

/// Where the record cannot be read or kept, nothing is the add-on's (and no picture is taken for it: `tests_permit.rs`).
#[test]
fn without_its_record_nothing_is_the_add_on_s() {
    let b = bench("no-record");
    std::fs::write(b.dir.join("config").join("addon-records.json"), b"{ cut").unwrap();
    let core = b.another_run();
    core.grant(true);
    let a = core.open();
    // One begun all the same (the file went bad meanwhile) is nobody's but the person's.
    *b.ctl.addon_host.lock().unwrap() = Some(core.clone());
    core.inner.lock().unwrap().captures.push(Capture { handle: CaptureHandle::issue(), session: a.id(), epoch: b.ctl.identity_epoch(), member: "x".into(), serial: 9, recording: "r9".into(), game: None, segments: vec![9], world: None, dirs: Vec::new(), left: false });
    b.ctl.capture_serial.store(9, Ordering::Release);
    b.ctl.update(|s| s.capture.state = CaptureState::Starting);
    b.worker_started(9, "2026-11-23_11-00-00_Nobodys");
    assert!(a.captures().is_empty() && b.ctl.view().capture.state == CaptureState::Stopping, "nobody's, and recorded no further");
}

// ---- Blocker 2: which recording it stops ----

/// The add-on stops its own recording, by the handle of it: the person's, of any number, is not addressable.
#[test]
fn the_person_s_recording_is_never_stopped_for_the_add_on() {
    let b = bench("stop");
    let a = b.core.open();
    let picture = b.accepted(&a, 1);
    b.ctl.update(|s| s.capture.state = CaptureState::Recording);
    assert!(b.ctl.is_capturing());
    a.stop_capture(&picture).unwrap();
    assert!(!b.ctl.is_capturing(), "its own is stopped");
    // The person's, begun since: the old handle stops nothing, again and again, the session's end included.
    b.ctl.capture_serial.store(2, Ordering::Release);
    b.ctl.update(|s| s.capture.state = CaptureState::Recording);
    for _ in 0..3 {
        a.stop_capture(&picture).unwrap();
    }
    drop(a);
    assert_eq!(b.ctl.view().capture.state, CaptureState::Recording);
}

// ---- Blocker 3: which VRChat is its ----

#[test]
fn a_game_is_the_one_the_app_started_and_found_by_itself() {
    let b = bench("game");
    let a = b.core.open();
    // The person's own VRChat runs, and was there before.
    b.eyes.running.lock().unwrap().push((5, now() - 600));
    b.ctl.sides.set_roster(vec![run(5, 0, 9000, Driver::Person)]);
    let game = a.start_game(None, &beside(1)).unwrap();
    let args = b.machine.started.lock().unwrap().last().unwrap().clone();
    assert!(args.contains(&"--profile=1".to_string()) && args.iter().any(|a| a.starts_with("--osc=")) && !args.iter().any(|a| a.starts_with("vrchat://")), "{args:?}");
    // Not up yet; a VRChat the person starts meanwhile, however new, is not it.
    b.eyes.running.lock().unwrap().push((6, now()));
    b.core.inner.lock().unwrap().games[0].look_again();
    assert_eq!((a.game(&game).unwrap().pid, b.ctl.sides.marks()[0].pid), (None, None));
    b.eyes.running.lock().unwrap().retain(|(p, _)| *p != 6);
    b.comes_up(41, 50123);
    let seen = a.game(&game).unwrap();
    assert_eq!((seen.pid, seen.place.world_id.as_deref(), seen.account.as_ref().map(|a| a.0.as_str())), (Some(41), Some(WORLD), Some(USR)));
    assert_eq!(b.ctl.sides.marks()[0].query, Some(([127, 0, 0, 1], 50123).into()), "its service, as its own log says, on this computer");
    // Where it takes input is said, and not while the add-on is paused: everything else of it still is.
    assert!(seen.osc.is_some() && seen.osc_found);
    b.core.command(Command::Pause);
    let held = a.game(&game).unwrap();
    assert_eq!((held.osc, held.pid, held.place.world_id.as_deref()), (None, Some(41), Some(WORLD)));
    b.core.command(Command::Resume);
    assert_eq!(a.game(&game).unwrap().osc, seen.osc);
    // Its process goes and another takes its number: not it.
    for r in b.eyes.running.lock().unwrap().iter_mut().filter(|(p, _)| *p == 41) {
        r.1 += 3;
    }
    b.core.inner.lock().unwrap().games[0].look_again();
    assert_eq!(a.game(&game).unwrap().pid, None);
    assert_eq!(a.start_capture(&game, Photo3dLength::Quick, PictureMode::World).err(), Some(Refusal::GameGone));
    assert_eq!(a.camera(&game).err(), Some(Refusal::GameGone));
}

/// Two VRChats came up at once, or two logs: which is the start's would be a guess, and is not made.
#[test]
fn an_uncertain_game_is_nobody_s() {
    let b = bench("unsure");
    let a = b.core.open();
    let game = a.start_game(None, &beside(1)).unwrap();
    b.log("person", &["--no-vr".into()], &[]);
    b.eyes.running.lock().unwrap().push((6, now()));
    b.comes_up(41, 50123);
    assert_eq!(a.game(&game).unwrap().pid, None);
    assert_eq!(b.ctl.sides.side_pids(), Vec::<u32>::new(), "no process is taken from the person");
}

/// On the app's own account, its VRChat is told by the link of the instance the app made for that start, in its own log.
#[test]
fn the_main_game_is_the_one_whose_log_lists_the_app_s_own_link() {
    let b = bench("main");
    let a = b.core.open();
    let instance = InstanceHandle::issue();
    let epoch = b.ctl.identity_epoch();
    b.core.inner.lock().unwrap().instances.push(Instance { handle: instance.clone(), session: a.id(), epoch, world: WORLD.into(), instance: format!("7~private({USR})~region(eu)~nonce(x)"), made: Instant::now() });
    let start = Start { seat: Seat::Main { profile: 0, vr: false }, to: To::Made(instance.clone()), width: 1280, height: 720 };
    let game = a.start_game(None, &start).unwrap();
    let args = b.machine.started.lock().unwrap().last().unwrap().clone();
    let person = b.log("person", &["--no-vr".into(), "vrchat://launch?ref=vrchat.com&id=wrld_x:1".into()], &[]);
    let mine = b.log("mine", &args, &[]);
    let (person, mine) = (b.runs_as_main(6, person), b.runs_as_main(7, mine));
    b.ctl.sides.set_roster(vec![person]);
    b.core.inner.lock().unwrap().games[0].look_again();
    assert_eq!((a.game(&game).unwrap().pid, b.ctl.sides.main_pid()), (None, None), "the person's own, on the same profile");
    b.ctl.sides.set_roster(vec![mine]);
    b.core.inner.lock().unwrap().games[0].look_again();
    let seen = a.game(&game).unwrap();
    assert_eq!((seen.pid, b.ctl.sides.main_pid()), (Some(7), Some(7)));
    assert!(seen.started_into.is_some(), "the link it was started with");
    assert!(seen.account.is_none(), "whose account it is is the person's to know");
    a.release_game(&game).unwrap();
    assert_eq!(b.ctl.sides.main_pid(), None);
}

/// The app's own start arbitration: a profile the person runs, or Home starts, is not the add-on's; nor a start too many.
#[test]
fn a_start_is_refused_where_the_person_s_is_or_there_are_enough() {
    let b = bench("arbitration");
    let a = b.core.open();
    b.eyes.running.lock().unwrap().push((5, now()));
    b.ctl.sides.set_roster(vec![run(5, 2, 9020, Driver::Person), run(6, 0, 9000, Driver::Person), run(7, 5, 9050, Driver::Left), run(8, 6, 9060, Driver::Person)]);
    b.eyes.running.lock().unwrap().extend([(6, now()), (7, now())]);
    assert_eq!(a.start_game(None, &beside(2)).err(), Some(Refusal::PersonsVrchat));
    assert_eq!(a.start_game(None, &beside(5)).err(), Some(Refusal::StartUnderWay), "one left running there: no account is in two");
    b.eyes.running.lock().unwrap().retain(|(p, _)| *p != 7);
    let claim = b.ctl.launcher_claim(3, orbiters_core::launcher::LaunchMode::Desktop).unwrap();
    assert_eq!(a.start_game(None, &beside(3)).err(), Some(Refusal::StartUnderWay));
    assert!(b.ctl.sides.marks().is_empty(), "a refused start leaves no mark");
    b.ctl.launcher_unclaim(claim);
    assert_eq!(a.start_game(None, &beside(0)).err(), Some(Refusal::NotYours), "the default profile is never beside");
    let first = a.start_game(None, &beside(3)).unwrap();
    assert_eq!(a.start_game(None, &beside(3)).err(), Some(Refusal::StartUnderWay), "one at a time on a profile");
    let other = b.core.open();
    assert_eq!(other.start_game(None, &beside(3)).err(), Some(Refusal::StartUnderWay), "another session's");
    a.start_game(None, &beside(4)).unwrap();
    assert_eq!(a.start_game(None, &beside(5)).err(), Some(Refusal::Full(2)));
    a.release_game(&first).unwrap();
    assert!(a.start_game(None, &beside(5)).is_ok());
    // A start that fails leaves nothing.
    b.machine.fails.store(true, Ordering::Relaxed);
    a.release_game(&a.start_game(None, &beside(6)).err().map_or_else(|| panic!(), |_| first.clone())).unwrap_err();
    assert!(!b.ctl.sides.marks().iter().any(|m| m.profile == 6));
}

/// A VRChat the app started for this member before is given back to a new session, by the app's record and the game's own log;
/// one nothing was recorded of is not.
#[test]
fn a_game_left_running_is_resumed_only_by_the_app_s_own_record() {
    let b = bench("resume");
    let a = b.core.open();
    assert_eq!(a.resume_game(1).err(), Some(Refusal::NotYours));
    let game = b.game(&a, 1, 41, 50123);
    let second = b.core.open();
    assert_eq!(second.resume_game(1).err(), Some(Refusal::StartUnderWay), "another session holds it");
    drop(a);
    assert!(b.ctl.sides.marks().is_empty());
    let again = second.resume_game(1).unwrap();
    assert!(again != game && second.game(&again).unwrap().pid == Some(41) && second.game(&game).is_err());
    drop(second);
    // Another member's record says nothing of it.
    b.ctl.sign_in_for_test("b");
    b.core.grant(true);
    assert_eq!(b.core.open().resume_game(1).err(), Some(Refusal::NotYours));
}

/// The camera goes where the app found that game's own service, with what the app itself read there; the person choosing
/// another, pressing Record or stopping meanwhile has it at once, and no picture starts.
#[test]
fn the_camera_is_lent_by_the_app_and_taken_by_the_person_at_any_moment() {
    let b = bench("loan");
    let a = b.core.open();
    let game = b.game(&a, 1, PID, oscquery());
    // While the person's own VRChat runs, or they chose this one, it is theirs.
    b.ctl.sides.set_roster(vec![run(5, 0, 9000, Driver::Person), run(41, 1, 9010, Driver::Person)]);
    assert_eq!(a.start_capture(&game, Photo3dLength::Quick, PictureMode::World).err(), Some(Refusal::PersonsVrchat));
    b.ctl.sides.set_roster(vec![run(41, 1, 9010, Driver::Person)]);
    b.ctl.sides.choose(Some(41));
    assert_eq!(a.start_capture(&game, Photo3dLength::Quick, PictureMode::World).err(), Some(Refusal::ChosenByPerson));
    b.ctl.sides.choose(None);
    b.ctl.update(|s| s.capture.state = CaptureState::Recording);
    assert_eq!(a.start_capture(&game, Photo3dLength::Quick, PictureMode::World).err(), Some(Refusal::Recording));
    b.idle();
    assert!(b.ctl.sides.lent().is_none(), "refused, nothing is lent");
    for (how, press) in [
        ("Record", (|c: &Shared| drop(c.start_capture(crate::controller::CapturePurpose::CameraOverlay))) as fn(&Shared)),
        ("another VRChat", |c| drop(c.choose_vrchat(None))),
        ("the session's end", |c| c.addon_host.lock().unwrap().clone().unwrap().close(1)),
    ] {
        let taken = std::thread::scope(|s| {
            let picture = s.spawn(|| a.start_capture(&game, Photo3dLength::Quick, PictureMode::World));
            let until = Instant::now() + Duration::from_secs(9);
            while b.ctl.sides.lent().is_none() {
                assert!(Instant::now() < until, "{how}: never lent");
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(b.ctl.sides.lent().unwrap().query.map(|q| q.ip().is_loopback()), Some(true));
            assert!(b.ctl.camera_pose().is_some(), "its own pose, read by the app");
            press(&b.ctl);
            picture.join().unwrap()
        });
        assert!(matches!(taken, Err(Refusal::TakenByPerson | Refusal::NotAuthorised | Refusal::SessionOver)), "{how}: {taken:?}");
        assert!(b.ctl.sides.lent().is_none() && b.core.inner.lock().unwrap().loan.is_none(), "{how}: it is the person's");
        assert_eq!(b.ctl.recording_number(), 0, "{how}: nothing was recorded");
    }
}

// ---- Major 2: what is held ends with its holder ----

/// A session that goes leaves nothing held: no profile barred, no main VRChat, no reservation, no camera, no hold on
/// reconstructions, nothing asked of the person.
#[test]
fn a_session_that_goes_leaves_nothing_held() {
    let b = bench("crash");
    let (a, _) = rich(&b);
    let unproven = a.start_game(None, &beside(4)).unwrap();
    assert_eq!(a.set_environment(true).err(), Some(Refusal::AskedPerson(Class::Environment)));
    assert_eq!(b.ctl.view().addon_consent.requests.len(), 1);
    b.core.tick();
    assert!(b.ctl.reconstructions_held_until.lock().unwrap().is_some(), "held while its game starts");
    assert_eq!(b.ctl.sides.marks().len(), 2);
    drop(a);
    assert!(b.ctl.sides.marks().is_empty() && b.ctl.sides.main_pid().is_none() && b.ctl.sides.lent().is_none());
    assert!(b.ctl.reconstructions_held_until.lock().unwrap().is_none());
    assert!(b.ctl.view().addon_consent.requests.is_empty());
    let inner = b.core.inner.lock().unwrap();
    assert!(inner.games.is_empty() && inner.leases.is_empty() && inner.instances.is_empty() && inner.captures.is_empty() && inner.media.is_empty());
    drop(inner);
    assert!(!b.ctl.launcher_profile_barred(4) && b.core.open().game(&unproven).is_err());
}

/// What is held ends by itself: a reservation, a mark of a start that never came up, a hold on reconstructions.
#[test]
fn what_is_held_ends_by_itself() {
    let b = bench("deadlines");
    let a = b.core.open();
    a.start_game(None, &beside(4)).unwrap();
    {
        let mut inner = b.core.inner.lock().unwrap();
        let epoch = inner.epoch;
        inner.leases.push(Lease { handle: LeaseHandle::issue(), session: a.id(), epoch, token: 1, ends: Instant::now() });
        inner.games[0].launched -= games::HOLDS + Duration::from_secs(1);
        inner.games[0].look_again();
    }
    b.core.tick();
    assert!(b.core.inner.lock().unwrap().leases.is_empty());
    assert!(b.ctl.sides.marks().is_empty(), "Home may have that profile again");
    assert!(b.ctl.reconstructions_held_until.lock().unwrap().is_none());
}

/// The person's word ends what was lent and queued, at the next look at the latest; a game's handle stays, to close it.
#[test]
fn the_person_s_word_ends_what_was_lent() {
    let b = bench("word");
    let (a, own) = rich(&b);
    b.core.grant(false);
    b.core.tick();
    assert!(b.core.inner.lock().unwrap().leases.is_empty());
    assert!(a.game(&own.game).is_ok());
    assert_eq!(a.start_game(None, &beside(2)).err(), Some(Refusal::NotAuthorised));
}

// ---- Blocker 4: what reaches outside ----

#[test]
fn nothing_reaches_outside_without_the_person_s_word_for_that_kind_of_thing() {
    let b = bench("consent");
    let (a, own) = rich(&b);
    b.core.been_in(&b.ctl, WORLD);
    std::fs::write(b.dir.join("captures").join("2026-11-23_10-00-00_Mine").join("data.bin"), [0u8; 64]).unwrap();
    // Off until switched on.
    assert_eq!(a.create_private_instance(WORLD, "eu").err(), Some(Refusal::NeedsPermission(Class::Instances)));
    assert_eq!(a.label(WORLD, "mirror", true, None).err(), Some(Refusal::NeedsPermission(Class::Labels)));
    // Asked, each time, with what it is about.
    assert_eq!(a.set_environment(true).err(), Some(Refusal::AskedPerson(Class::Environment)));
    assert_eq!(a.set_environment(true).err(), Some(Refusal::AskedPerson(Class::Environment)));
    let asked = b.ctl.view().addon_consent.requests.clone();
    assert_eq!(asked.len(), 1, "the same thing is asked once: {asked:?}");
    assert!(asked[0].about.contains("development"));
    // The add-on cannot answer: there is no request of the host's for it, and its commands never reach it.
    b.core.command(Command::Answer { request: asked[0].id, allow: false });
    assert_eq!(a.set_environment(true).err(), Some(Refusal::Declined(Class::Environment)));
    assert!(!b.ctl.with_settings(|s| s.development));
    let before = b.ctl.identity_epoch();
    assert_eq!(a.share_media(std::slice::from_ref(&own.media)).err(), Some(Refusal::AskedPerson(Class::Pictures)));
    b.core.command(Command::Permission { class: Class::Environment, on: true });
    assert!(b.ctl.view().addon_consent.allowed.is_empty(), "never once and for all");
    assert_eq!(b.ctl.identity_epoch(), before);
    // What was asked is asked no more once the identity changed, and an answer that comes late does nothing.
    let waiting = b.ctl.view().addon_consent.requests.iter().find(|r| r.class == Class::Pictures).unwrap().id;
    b.ctl.sign_in_for_test("b");
    b.core.grant(true);
    assert!(b.ctl.view().addon_consent.requests.is_empty());
    b.core.command(Command::Answer { request: waiting, allow: true });
    assert_eq!(a.share_media(std::slice::from_ref(&own.media)).err(), Some(Refusal::NotYours));
}

/// A picture's files go only when the person said so for that picture and that much of it; what is nowhere else is not asked.
#[test]
fn a_picture_s_files_go_only_with_the_person_s_word() {
    let b = bench("delete");
    let (a, own) = rich(&b);
    let dir = b.dir.join("captures").join("2026-11-23_10-00-00_Mine");
    assert_eq!(a.free_capture(&own.capture, true).err(), Some(Refusal::NotPublished), "it would be lost: the person is not even asked");
    assert_eq!(a.free_capture(&own.capture, false).err(), Some(Refusal::NotMade));
    assert!(b.ctl.view().addon_consent.requests.is_empty());
    // Its reconstruction failed: nothing to publish, and nothing to lose.
    b.ctl.reconstruction_failures.lock().unwrap().insert(dir.clone(), "no".into());
    assert_eq!(a.free_capture(&own.capture, true).err(), Some(Refusal::AskedPerson(Class::Delete)));
    assert!(dir.is_dir());
    let request = b.ctl.view().addon_consent.requests[0].clone();
    assert!(request.about.contains("A World"), "{request:?}");
    b.core.command(Command::Answer { request: request.id, allow: true });
    // Allowed, and the recording started again meanwhile: not now.
    b.ctl.update(|s| {
        s.capture.session_dir = Some(dir.clone());
        s.capture.state = CaptureState::Recording;
    });
    assert_eq!(a.free_capture(&own.capture, true).err(), Some(Refusal::Recording));
    b.idle();
    std::fs::write(dir.join(orbiters_core::contracts::manifest::MANIFEST_FILE), b"{}").unwrap();
    a.free_capture(&own.capture, true).unwrap();
    assert!(!dir.exists() && a.captures().is_empty());
    assert_eq!(b.ctl.view().addon_consent.uses.len(), 1, "and it shows");
    assert_eq!(a.free_capture(&own.capture, true).err(), Some(Refusal::NotYours), "its record went with it");
}

// ---- Major 3: what it reads ----

#[test]
fn what_is_read_has_nothing_of_the_person_s_in_it() {
    let b = bench("secrets");
    let (a, own) = rich(&b);
    let secret = "SECRET-OF-THE-PERSON";
    b.ctl.sides.set_roster(vec![
        VrchatRun { account: Some((format!("usr_{secret}"), secret.into())), world: Some(secret.into()), log: Some(PathBuf::from(secret)), ..run(5, 0, 9000, Driver::Person) },
        run(41, 1, 9010, Driver::Person),
    ]);
    b.ctl.update(|s| {
        s.vrchat.world.world_name = Some(secret.into());
        s.vrchat.world.instance = Some(secret.into());
        s.vrchat.world.local_player = Some(secret.into());
        s.vrchat.world.avatar_name = Some(secret.into());
        s.vrchat.running = true;
        s.vrchat.pid = Some(5);
        s.capture.error = Some(secret.into());
        s.capture.session_dir = Some(PathBuf::from(secret));
        s.reconstruct_queue = vec![PathBuf::from(secret)].into();
        s.bridge.token = Some(secret.into());
    });
    let read = [
        format!("{:?}", a.state()),
        format!("{:?}", a.game(&own.game)),
        format!("{:?}", a.capture(&own.capture)),
        format!("{:?}", a.captures()),
        format!("{:?}", a.environment()),
        format!("{:?}", a.labels(WORLD, false)),
        format!("{:?}", a.world_media(WORLD)),
        format!("{:?}", a.space()),
        format!("{:?}", a.camera(&own.game)),
    ];
    for said in &read {
        assert!(!said.contains(secret), "{said}");
        assert!(!said.contains("orbit-test"), "{said}");
    }
    let state = a.state();
    assert_eq!((state.others, state.games.unwrap().iter().map(|g| g.pid).collect::<Vec<_>>()), (vec![5], vec![41]), "that it runs, and no more");
    // What VRChat's API said is passed on without its words.
    let error: anyhow::Error = VrchatError::Refused(403, secret.into()).into();
    assert_eq!(vrchat_refusal(&error), VrchatRefusal::Refused(403));
    assert_eq!(vrchat_refusal(&anyhow::anyhow!("{secret}")), VrchatRefusal::Other);
}

#[test]
fn vrchats_answers_are_passed_on_for_what_they_are() {
    let of = |e: VrchatError| vrchat_refusal(&e.into());
    assert_eq!(of(VrchatError::RateLimited(Duration::from_secs(61))), VrchatRefusal::RateLimited(Duration::from_secs(61)));
    assert_eq!((of(VrchatError::Unauthorized), of(VrchatError::Disabled)), (VrchatRefusal::SignedOut, VrchatRefusal::SignedOut));
    assert_eq!((of(VrchatError::NotFound), of(VrchatError::Unavailable)), (VrchatRefusal::NotFound, VrchatRefusal::Unavailable));
}

/// An error that names a folder, a file or an address is not passed on; a sentence is.
#[test]
fn an_error_s_words_are_passed_on_without_the_person_s_folders() {
    use super::session::plain;
    assert_eq!(plain("Move VRChat's camera once.".into()), "Move VRChat's camera once.");
    for named in [r"C:\Users\someone\x is missing", "/Users/someone/x is missing", "/home/someone/x", "https://host/x?token=y refused"] {
        assert!(!plain(named.into()).contains("someone") && !plain(named.into()).contains("token"), "{named}");
    }
}

/// What the add-on says of itself decides nothing the app can say itself: which VRChats are its, whether the account has it.
#[test]
fn the_add_on_s_word_for_itself_is_not_the_app_s() {
    use crate::addon::shown::Status;
    let b = bench("status");
    let (_a, _) = rich(&b);
    b.ctl.show_addon(Status { allowed: true, driven: vec![5, 41], listening: true, ..Default::default() });
    assert_eq!((b.ctl.view().bridge.allowed, b.ctl.view().bridge.driven.clone()), (true, vec![41]), "never the person's VRChat");
    b.core.grant(false);
    b.core.command(Command::Pause);
    b.ctl.show_addon(Status { allowed: true, listening: true, ..Default::default() });
    assert!(!b.ctl.view().bridge.allowed && b.ctl.view().bridge.paused == Some(crate::addon::shown::Paused::Held) && b.ctl.view().addon_consent.held);
}

#[test]
fn only_an_exact_session_is_asked_to_quit() {
    assert_eq!(quit_command(Some("0.1.2"), "s").err(), Some(Refusal::ProgramTooOld), "an unqualified quit could end the person's");
    assert_eq!(quit_command(None, "s").err(), Some(Refusal::ProgramTooOld));
    assert_eq!(quit_command(Some("0.1.3"), "s-1").unwrap()[3..], ["--session".to_string(), "s-1".into()]);
}

/// The command line is the app's: whatever is asked, it has nothing else in it.
#[test]
fn a_start_s_command_line_is_the_app_s_own() {
    let args = games::arguments(Seat::Beside { profile: 1, vr: false }, false, 99_999, 1, None);
    assert_eq!(args, ["--no-vr", "-screen-fullscreen", "0", "-screen-width", "3840", "-screen-height", "360", "--profile=1", "--osc=9010:127.0.0.1:9011"]);
    let args = games::arguments(Seat::Main { profile: 0, vr: true }, true, 1280, 720, Some("vrchat://x"));
    assert_eq!(args, ["-screen-fullscreen", "0", "-screen-width", "1280", "-screen-height", "720", "--profile=0", "vrchat://x"], "beside the add-on's others, named");
    assert!(!games::arguments(Seat::Main { profile: 0, vr: false }, false, 1280, 720, None).iter().any(|a| a.starts_with("--profile")));
}

/// verify4-r24, Major 1: the person's Stop (and the switch off in Settings) gives them the main session's VRChat at once, though it
/// still runs: the desktop's camera column, the Capture page, Join and Go there are theirs in it again. A side session's stays the
/// add-on's, to be closed.
#[test]
fn verify4_stop_gives_the_main_game_back_to_the_person() {
    for off in [(|b: &Bench| assert!(b.core.command(Command::Stop).is_some())) as fn(&Bench), |b| {
        b.ctl.update(|s| s.settings.experimental.vrchat_bridge = false);
        b.core.tick();
    }] {
        let b = bench("v4stop");
        let a = b.core.open();
        let instance = InstanceHandle::issue();
        let epoch = b.ctl.identity_epoch();
        b.core.inner.lock().unwrap().instances.push(Instance { handle: instance.clone(), session: a.id(), epoch, world: WORLD.into(), instance: format!("7~private({USR})~region(eu)~nonce(x)"), made: Instant::now() });
        let side = b.game(&a, 1, PID, oscquery());
        b.ctl.sides.set_roster(Vec::new());
        let start = Start { seat: Seat::Main { profile: 0, vr: false }, to: To::Made(instance.clone()), width: 1280, height: 720 };
        let game = a.start_game(None, &start).unwrap();
        let args = b.machine.started.lock().unwrap().last().unwrap().clone();
        let mine = b.log("mine", &args, &[]);
        b.ctl.sides.set_roster(vec![b.runs_as_main(7, mine)]);
        b.core.inner.lock().unwrap().games.iter_mut().for_each(Game::look_again);
        assert_eq!(a.game(&game).unwrap().pid, Some(7));
        assert_eq!((b.ctl.sides.main_pid(), b.core.driven()), (Some(7), vec![7, PID]));
        off(&b);
        assert_eq!((b.ctl.sides.main_pid(), b.core.driven()), (None, vec![PID]), "theirs at once");
        for _ in 0..3 {
            b.core.tick();
        }
        assert_eq!((b.ctl.sides.main_pid(), b.core.driven()), (None, vec![PID]), "and from then on");
        assert!(a.game(&side).is_ok() && a.game(&game).is_err());
    }
}

/// verify4-r24, Major 3: each way Home starts a VRChat takes back a start reserved for the add-on and not made yet.
#[test]
fn verify4_home_s_starts_take_back_a_start_reserved_for_the_add_on() {
    use orbiters_core::launcher::{Action, LaunchMode, Place};
    let there = || Place { world_id: WORLD.into(), world_name: String::new(), world_picture: String::new(), instance_id: "77777~region(eu)".into(), access: orbiters_core::launcher::InstanceAccess::Public, region: "eu".into() };
    let mode = LaunchMode::Desktop;
    for (how, action) in [
        ("Play", Action::Play { mode, destination: None }),
        ("Play there", Action::Play { mode, destination: Some(there()) }),
        ("PlayOn", Action::PlayOn { mode, profile: 3 }),
        ("PlayAt", Action::PlayAt { mode, profile: 3, destination: there() }),
        ("a lost game started again", Action::RestartLostGame { session: "lost".into() }),
    ] {
        let b = bench("v4home");
        *b.machine.lost.lock().unwrap() = Some("lost".into());
        let a = b.core.open();
        let lease = LeaseHandle::issue();
        let epoch = b.ctl.identity_epoch();
        b.core.inner.lock().unwrap().leases.push(Lease { handle: lease.clone(), session: a.id(), epoch, token: 77, ends: Instant::now() + Duration::from_secs(600) });
        b.ctl.launcher_do(action);
        assert!(b.core.inner.lock().unwrap().leases.is_empty(), "{how}: the person's start waits for nobody's");
        assert_eq!(a.start_game(Some(lease), &beside(1)).err(), Some(Refusal::NotYours), "{how}: what was reserved is gone");
    }
}
