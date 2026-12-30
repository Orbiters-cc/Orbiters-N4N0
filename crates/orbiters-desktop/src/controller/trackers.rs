//! Body trackers across the app: SlimeVR's server as a quiet child, what goes into it and what comes out (`docs/trackers.md`).
//!
//! **Nothing runs, listens or is read for somebody who added none.** One thread is there once somebody did, or while they do. It keeps the
//! server only while VRChat is in the headset or the page is shown, and for a moment after ([`LINGER`]).
//!
//! - [`flow`]: what the person sees and presses, the first time step by step;
//! - [`keep`]: what is known of their trackers, and what their other computers are told of it;
//! - [`parts`]: getting the server and its Java;
//! - [`session`]: a game's way for the trackers, and the headset's poses from the engine.

mod flow;
mod keep;
mod parts;
#[cfg(target_os = "macos")]
pub(super) mod session;
/// No engine of ours runs VRChat here.
#[cfg(not(target_os = "macos"))]
pub(super) mod session {
    use orbiters_trackers::{osc, Pose, Tracker};
    pub(in crate::controller) const PANEL: &str = "--panel";
    pub(in crate::controller) fn start(_features: &[String]) -> Option<String> {
        None
    }
    pub(super) fn want(_on: bool) {}
    pub(super) fn find_again() {}
    pub(super) fn there() -> bool {
        false
    }
    pub(super) fn over(_starting: bool) {}
    pub(super) fn give(_points: &[Tracker], _head: Option<&Pose>, _now: i64, _send: impl FnOnce(Vec<osc::Message>)) {}
    pub(super) fn face() -> Option<osc::Message> {
        None
    }
    pub(super) fn look(_seen: &mut u64) -> Option<(Option<Pose>, [Option<Pose>; 2])> {
        None
    }
}

use super::{Controller, NoticeKind, Shared};
use crate::body_trackers::{Ask, Getting, Problem, Server as Runs, Status};
use flow::{Do, Flow};
use keep::Kept;
use orbiters_core::launcher::{Game, LaunchMode};
use orbiters_core::locks::*;
use orbiters_core::{log_info, log_warn};
use orbiters_slimevr::{Event, Link, NoStart, Reset, Server, Setup, Step};
use orbiters_trackers::record::Word as Said;
use orbiters_trackers::{osc, Part};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

pub(super) use keep::Stored;

/// The page says every two seconds that it is shown.
const SHOWN: Duration = Duration::from_secs(5);
/// The server stays so long after the last one who needed it: a page left and opened again finds the trackers there.
const LINGER: Duration = Duration::from_secs(20);
/// After one that did not start or ended by itself.
const AGAIN: Duration = Duration::from_secs(10);
/// And so often at most before the person is asked.
const TRIES: u32 = 3;
const TURN: Duration = Duration::from_millis(250);
/// With no server: how soon a game in the headset is seen.
const REST: Duration = Duration::from_secs(1);

enum Msg {
    Ask(Ask),
    /// Of the server with this number.
    Event(u32, Event),
    Getting(Getting),
    Got(Result<parts::Parts, String>),
    /// Another computer told something.
    Told,
    /// Quit: the server ends, and whoever waits is told.
    Stop(Sender<()>),
}

/// The controller's hold on them.
#[derive(Default)]
pub(super) struct Trackers {
    /// What is kept in the file, once it was needed.
    kept: Mutex<Option<Kept>>,
    to: Mutex<Option<Sender<Msg>>>,
}

fn folder() -> PathBuf {
    orbiters_core::paths::local_data_root().join("Trackers")
}

fn kept_file() -> PathBuf {
    folder().join("kept.json")
}

fn setup(parts: &parts::Parts) -> Setup {
    Setup { java: parts.java.clone(), jar: parts.jar.clone(), folder: folder().join("SlimeVR"), port: Setup::PORT, receivers: false }
}

/// Nanoseconds of the one clock poses are stamped with: the engine's on a Mac.
fn clock() -> i64 {
    #[cfg(target_os = "macos")]
    return orbiters_trackers::memory::now_ns();
    #[cfg(not(target_os = "macos"))]
    {
        static FROM: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        FROM.get_or_init(Instant::now).elapsed().as_nanos() as i64 + 1
    }
}

impl Controller {
    /// At the service's start: for somebody with trackers here, what is known of them is shown, and a game in the headset is waited for.
    pub fn trackers_start(self: &Shared) {
        if !cfg!(target_os = "macos") || !kept_file().is_file() {
            return;
        }
        if self.with_trackers(|kept| kept.added) {
            self.trackers_thread();
        } else {
            self.trackers_elsewhere();
        }
    }

    /// Reads or changes what is kept.
    fn with_trackers<R>(&self, f: impl FnOnce(&mut Kept) -> R) -> R {
        f(self.trackers.kept.locked().get_or_insert_with(|| Kept::read(&kept_file())))
    }

    fn keep_trackers(&self) {
        if let Err(e) = self.with_trackers(|kept| std::fs::create_dir_all(folder()).and_then(|()| kept.write(&kept_file()))) {
            log_warn!("trackers: what is known of them could not be kept: {e}", e = e); // i18n: not shown (the log)
        }
    }

    fn trackers_elsewhere(&self) {
        let elsewhere = self.with_trackers(|kept| !kept.added && !kept.trackers.is_empty());
        self.update_if(|s| (s.trackers.elsewhere != elsewhere).then(|| s.trackers.elsewhere = elsewhere).is_some());
    }

    /// What a surface asks.
    pub fn trackers_ask(self: &Shared, ask: Ask) {
        let running = self.trackers.to.locked().is_some();
        // The page of somebody who has none asks for nothing.
        if !running && (ask != Ask::Add || !crate::body_trackers::offered(&self.view())) {
            return;
        }
        self.trackers_thread();
        self.trackers_tell(Msg::Ask(ask));
    }

    fn trackers_tell(&self, msg: Msg) {
        if let Some(to) = &*self.trackers.to.locked() {
            // (A thread that just ended takes none.)
            let _ = to.send(msg);
        }
    }

    fn trackers_thread(self: &Shared) {
        let mut to = self.trackers.to.locked();
        if to.is_some() || self.quitting.load(Ordering::Relaxed) {
            return;
        }
        let (send, take) = channel();
        let (ctl, me) = (Arc::downgrade(self), send.clone());
        if orbiters_core::threads::start("body-trackers", move || Worker::new(ctl, me).run(&take)) {
            *to = Some(send);
        }
    }

    /// The app quits: the server writes down what changed and ends, or is ended with this process.
    pub(super) fn trackers_stop(&self) {
        let (done, wait) = channel();
        if let Some(to) = self.trackers.to.locked().take() {
            if to.send(Msg::Stop(done)).is_ok() {
                // (What is not written down by then is found in its folder at the next start.)
                let _ = wait.recv_timeout(Duration::from_secs(3));
            }
        }
    }

    /// The items the sync is asked for beside those it has; none where nothing is known of trackers, here or there.
    pub(super) fn trackers_items(&self) -> Vec<String> {
        if self.trackers.kept.locked().is_none() && !kept_file().is_file() {
            return Vec::new();
        }
        self.with_trackers(|kept| kept.items())
    }

    /// Takes what the member's other computers said, and writes what they are to be told: `write` puts one item over the version read.
    pub(super) fn trackers_meet(&self, stored: &std::collections::BTreeMap<String, Stored>, mut write: impl FnMut(&keep::Write) -> bool) {
        let (changed, writes) = self.with_trackers(|kept| kept.meet(stored, super::unix_ms() as i64));
        for w in &writes {
            // One that was changed there meanwhile is read again at the next turn.
            if !write(w) {
                break;
            }
            self.with_trackers(|kept| kept.told(&w.item));
        }
        if changed || !writes.is_empty() {
            self.keep_trackers();
        }
        if changed {
            self.trackers_elsewhere();
            self.trackers_tell(Msg::Told);
        }
    }

    fn trackers_osc(&self, messages: Vec<osc::Message>) {
        let messages = messages.into_iter().map(|m| (m.address, m.values.map(rosc::OscType::Float).to_vec())).collect();
        if let Some(osc) = &*self.osc.locked() {
            osc.send_steadily(messages);
        }
    }
}

/// A server, the word to it, and who feeds it the headset.
struct Running {
    server: Server,
    link: Option<Arc<Link>>,
    feeds: Arc<AtomicBool>,
}

impl Running {
    fn stop(mut self) {
        self.feeds.store(false, Ordering::Relaxed);
        drop(self.link.take());
        self.server.stop();
    }
}

struct Worker {
    ctl: Weak<Controller>,
    me: Sender<Msg>,
    flow: Flow,
    parts: Option<parts::Parts>,
    getting: Option<Getting>,
    stop_getting: Arc<AtomicBool>,
    running: Option<Running>,
    /// The server's number, so that an old one's last words are not taken for the new one's.
    number: u32,
    starting: bool,
    problem: Option<Problem>,
    tries: u32,
    not_before: Instant,
    shown: Option<Instant>,
    needed: Instant,
    /// A game is in the headset.
    playing: bool,
    network: Option<(Instant, bool)>,
}

impl Worker {
    fn new(ctl: Weak<Controller>, me: Sender<Msg>) -> Self {
        let now = Instant::now();
        Self {
            ctl,
            me,
            flow: Flow::new(now),
            parts: None,
            getting: None,
            stop_getting: Arc::default(),
            running: None,
            number: 0,
            starting: false,
            problem: None,
            tries: 0,
            not_before: now,
            shown: None,
            needed: now,
            playing: false,
            network: None,
        }
    }

    fn run(mut self, take: &Receiver<Msg>) {
        self.parts = parts::ready(&folder(), false);
        if let Some(ctl) = self.ctl.upgrade() {
            session::want(ctl.with_trackers(|kept| kept.added) && self.parts.is_some());
        }
        loop {
            let first = take.recv_timeout(if self.running.is_some() || self.getting.is_some() || self.page() { TURN } else { REST });
            let Some(ctl) = self.ctl.upgrade() else { break };
            if matches!(first, Err(RecvTimeoutError::Disconnected)) {
                break;
            }
            let mut messages: Vec<Msg> = first.into_iter().collect();
            messages.extend(take.try_iter());
            for msg in messages {
                if let Msg::Stop(done) = msg {
                    self.end(&ctl);
                    let _ = done.send(());
                    return;
                }
                self.message(&ctl, msg);
            }
            self.turn(&ctl);
            self.show(&ctl);
        }
        self.stop_getting.store(true, Ordering::Relaxed);
        if let Some(running) = self.running.take() {
            running.stop();
        }
    }

    fn page(&self) -> bool {
        self.shown.is_some_and(|at| at.elapsed() < SHOWN)
    }

    fn message(&mut self, ctl: &Shared, msg: Msg) {
        let now = Instant::now();
        match msg {
            Msg::Ask(ask) => {
                self.shown = Some(now);
                match ask {
                    Ask::Look => return,
                    Ask::Add | Ask::TryAgain => {
                        (self.problem, self.tries, self.not_before) = (None, 0, now);
                        if self.parts.is_none() {
                            self.get();
                        }
                        if ask == Ask::Add {
                            ctl.with_trackers(|kept| kept.added = true);
                            ctl.keep_trackers();
                        }
                    }
                    Ask::Off => return self.off(ctl),
                    _ => {}
                }
                let out = ctl.with_trackers(|kept| self.flow.ask(ask, kept, now));
                self.act(ctl, out);
            }
            Msg::Event(number, event) => {
                if number != self.number || self.running.is_none() {
                    return;
                }
                if let Event::Reset { kind: Reset::Full | Reset::Direction, step: Step::Done } = &event {
                    if let Some(face) = session::face() {
                        ctl.trackers_osc(vec![face]);
                    }
                }
                if let Event::Ended(why) = &event {
                    log_warn!("trackers: the server's word ended: {why}", why = orbiters_core::app_log::Word(match why { orbiters_slimevr::Ended::Closed => "closed", orbiters_slimevr::Ended::Refused => "refused", orbiters_slimevr::Ended::Misread => "misread" })); // i18n: not shown (the log)
                    self.end(ctl);
                    self.failed(now);
                    return;
                }
                let out = ctl.with_trackers(|kept| self.flow.event(&event, kept, now));
                self.act(ctl, out);
            }
            Msg::Getting(how) => self.getting = Some(how),
            Msg::Got(got) => {
                self.getting = None;
                match got {
                    // (Turned off meanwhile.)
                    _ if !ctl.with_trackers(|kept| kept.added) => parts::remove(&folder()),
                    Ok(parts) => {
                        self.parts = Some(parts);
                        session::want(true);
                    }
                    Err(why) => {
                        log_warn!("trackers: what the server needs was not got: {why}", why = why); // i18n: not shown (the log)
                        self.problem = Some(Problem::NoDownload);
                    }
                }
            }
            // (Given to the server at its next start: it is not disturbed in a game for it.)
            Msg::Told => {}
            Msg::Stop(_) => {}
        }
    }

    /// None are used on this computer any more: what was downloaded for them goes. Where each is worn is kept.
    fn off(&mut self, ctl: &Shared) {
        self.end(ctl);
        ctl.with_trackers(|kept| kept.added = false);
        ctl.keep_trackers();
        session::want(false);
        self.stop_getting.store(true, Ordering::Relaxed);
        self.flow = Flow::new(Instant::now());
        (self.parts, self.problem) = (None, None);
        parts::remove(&folder());
    }

    fn get(&mut self) {
        // (No test asks the network.)
        if self.getting.is_some() || cfg!(test) {
            return;
        }
        self.getting = Some(Getting::Downloading { percent: 0, megabytes: (orbiters_slimevr::parts::List::ours().bytes() / 1_000_000) as u16 });
        // (One that was told to stop hears no other word.)
        self.stop_getting = Arc::default();
        let (me, stop) = (self.me.clone(), self.stop_getting.clone());
        let started = orbiters_core::threads::start("trackers-parts", move || {
            let got = parts::get(&folder(), &|how| drop(me.send(Msg::Getting(how))), &stop);
            let _ = me.send(Msg::Got(got.map_err(|e| format!("{e:#}"))));
        });
        if !started {
            (self.getting, self.problem) = (None, Some(Problem::NoDownload));
        }
    }

    fn act(&mut self, ctl: &Shared, all: Vec<Do>) {
        for one in all {
            let link = self.running.as_ref().and_then(|r| r.link.clone());
            let sensor = |serial: &str| self.flow.sensors.iter().find(|s| s.tracker.serial == serial);
            match one {
                Do::Keep => {
                    ctl.keep_trackers();
                    ctl.devices_tell();
                }
                // Only a server that does not run takes one out: it starts again without it.
                Do::Remove(_) => {
                    if self.running.is_some() {
                        self.end(ctl);
                    }
                }
                _ => {
                    let Some(link) = link else { continue };
                    match one {
                        Do::Accept(who) => drop(link.accept(&who)),
                        Do::Ignore(who) => drop(link.ignore(&who)),
                        Do::Place(serial, part) => drop(sensor(&serial).map(|s| link.assign(s, part))),
                        Do::Rename(serial, name) => {
                            // (The server sets the part again with a name: the one it has now.)
                            let part: Option<Part> = ctl.with_trackers(|kept| kept.tracker(&serial)?.part.as_ref().and_then(Said::known));
                            if let Some(mut s) = sensor(&serial).cloned() {
                                s.tracker.part = part;
                                link.rename(&s, &name);
                            }
                        }
                        Do::Eyes(metres) => drop(link.eyes(metres)),
                        Do::Taps(on) => drop(link.listen_for_taps(on)),
                        Do::Reset(kind, after) => drop(link.reset(kind, &[], after)),
                        Do::StopReset => drop(link.cancel_reset()),
                        Do::Keep | Do::Remove(_) => {}
                    }
                }
            }
        }
    }

    fn turn(&mut self, ctl: &Shared) {
        let now = Instant::now();
        let view = ctl.view();
        let (vr, starting) = match view.launcher.game {
            Game::Running(LaunchMode::Vr) => (true, false),
            Game::Starting(LaunchMode::Vr) => (true, true),
            _ => (false, false),
        };
        if vr && !self.playing {
            self.flow.game_began();
            if !starting {
                session::find_again();
            }
        }
        self.playing = vr;
        if !vr {
            session::over(true);
        }
        if self.running.as_mut().is_some_and(|r| !r.server.runs()) {
            log_warn!("trackers: the server ended by itself"); // i18n: not shown (the log)
            self.end(ctl);
            self.failed(now);
        }
        let added = ctl.with_trackers(|kept| kept.added);
        if added && self.parts.is_none() && self.getting.is_none() && self.problem.is_none() && self.page() {
            // (Another version of N4N0 needs another server; or they were deleted.)
            self.get();
        }
        if added && (vr || self.page()) {
            self.needed = now;
            if self.running.is_none() && self.parts.is_some() && now >= self.not_before && self.tries < TRIES {
                self.start(ctl);
            }
        } else if self.running.is_some() && now > self.needed + LINGER {
            self.end(ctl);
        }
        if self.running.is_some() {
            let out = self.flow.tick(now);
            self.act(ctl, out);
        }
    }

    fn start(&mut self, ctl: &Shared) {
        let Some(parts) = parts::ready(&folder(), true) else {
            // What is there is not what was downloaded.
            (self.parts, self.problem) = (None, None);
            session::want(false);
            return self.get();
        };
        let setup = setup(&parts);
        self.parts = Some(parts);
        self.starting = true;
        self.show(ctl);
        let given = ctl.with_trackers(|kept| kept.give(&setup));
        ctl.keep_trackers();
        let made = given.map_err(NoStart::Io).and_then(|()| Server::start(&setup));
        self.starting = false;
        let now = Instant::now();
        match made.and_then(|server| self.connect(ctl, server)) {
            Ok(running) => {
                log_info!("trackers: the server runs"); // i18n: not shown (the log)
                (self.running, self.problem) = (Some(running), None);
                let out = self.flow.server_came(now);
                self.act(ctl, out);
            }
            Err(NoStart::AlreadyOpen) => {
                // Looked at again soon, for as long as it takes: only the person can end it.
                (self.problem, self.not_before) = (Some(Problem::SlimeVrOpen), now + Duration::from_secs(3));
            }
            Err(why) => {
                let (word, code) = match &why {
                    NoStart::Ended { code, .. } => ("it ended", code.unwrap_or(-1)), // i18n: not shown (the log)
                    NoStart::Silent => ("it did not answer", 0), // i18n: not shown (the log)
                    NoStart::Io(e) => ("the system refused", e.raw_os_error().unwrap_or(0)), // i18n: not shown (the log)
                    NoStart::AlreadyOpen => ("open already", 0), // i18n: not shown (the log)
                };
                log_warn!("trackers: the server did not start: {word} ({code})", word = orbiters_core::app_log::Word(word), code = code); // i18n: not shown (the log)
                self.failed(now);
            }
        }
    }

    fn connect(&mut self, ctl: &Shared, mut server: Server) -> Result<Running, NoStart> {
        self.number += 1;
        let (number, me, weak) = (self.number, self.me.clone(), Arc::downgrade(ctl));
        let link = server.connect(clock, move |event| match event {
            // On the link's own thread: a body goes straight into the game.
            Event::Body(body) => session::give(&body.points, body.head.as_ref(), clock(), |messages| {
                if let Some(ctl) = weak.upgrade() {
                    ctl.trackers_osc(messages);
                }
            }),
            event => drop(me.send(Msg::Event(number, event))),
        });
        let link = Arc::new(link?);
        let feeds = Arc::new(AtomicBool::new(true));
        let (to, on) = (link.clone(), feeds.clone());
        orbiters_core::threads::start("trackers-headset", move || feed(&to, &on));
        Ok(Running { server, link: Some(link), feeds })
    }

    fn failed(&mut self, now: Instant) {
        self.tries += 1;
        self.not_before = now + AGAIN;
        if self.tries >= TRIES {
            self.problem = Some(Problem::NoStart);
        }
    }

    /// The server ends, and what it knew is kept.
    fn end(&mut self, ctl: &Shared) {
        let Some(running) = self.running.take() else { return };
        session::give(&[], None, clock(), |_| {});
        running.stop();
        self.flow.server_gone();
        if let Err(e) = ctl.with_trackers(|kept| kept.settle(&folder().join("SlimeVR"))) {
            log_warn!("trackers: the server's folder could not be read: {e}", e = e); // i18n: not shown (the log)
        }
        ctl.keep_trackers();
        ctl.devices_tell();
    }

    /// Whether the system keeps the trackers' calls from us, looked at now and again while nobody answers.
    fn network_held(&mut self, now: Instant) -> bool {
        #[cfg(target_os = "macos")]
        if self.network.is_none_or(|(at, _)| now > at + Duration::from_secs(3)) {
            self.network = Some((now, orbiters_core::osc::local_network_held()));
        }
        let _ = now;
        self.network.is_some_and(|(_, held)| held)
    }

    fn show(&mut self, ctl: &Shared) {
        let now = Instant::now();
        let on = self.running.is_some();
        let list = ctl.with_trackers(|kept| self.flow.list(kept, on));
        let (added, eyes) = ctl.with_trackers(|kept| (kept.added, kept.body.as_ref().and_then(|b| b.eyes)));
        let in_game = on && self.playing && session::there();
        let problem = match self.problem {
            Some(problem) => Some(problem),
            None if self.playing && on && !in_game && matches!(ctl.view().launcher.game, Game::Running(_)) => Some(Problem::NotInGame),
            // In a game nobody is asked to look after trackers they left at home.
            None if on && self.page() && self.flow.quiet(now) => Some(if self.network_held(now) { Problem::LocalNetwork } else { Problem::NobodyAnswers }),
            None => None,
        };
        if in_game {
            for words in self.flow.notices(&list, now) {
                ctl.notify(NoticeKind::Warning, words);
            }
        }
        let status = Status {
            added,
            elsewhere: !added && ctl.with_trackers(|kept| !kept.trackers.is_empty()),
            getting: self.getting,
            server: match (on, self.starting) {
                (true, _) => Runs::On,
                (_, true) => Runs::Starting,
                _ => Runs::Off,
            },
            list,
            calling: self.flow.calling(),
            setup: self.flow.setup(),
            reset: self.flow.reset_shown(),
            problem,
            height_cm: eyes.map(flow::height_of),
            in_game,
        };
        ctl.update_if(|s| {
            let changed = *s.trackers != status;
            if changed {
                *s.trackers = status;
            }
            changed
        });
    }
}

/// The headset and the hands go to the server as often as they are new, for as long as it runs and a game has them.
fn feed(link: &Link, on: &AtomicBool) {
    let (mut seen, mut last) = (0, None::<Instant>);
    while on.load(Ordering::Relaxed) {
        if !session::there() {
            seen = 0;
            std::thread::sleep(Duration::from_millis(200));
        } else if let Some((head, hands)) = session::look(&mut seen) {
            link.place(head.as_ref(), [hands[0].as_ref(), hands[1].as_ref()]);
            last = Some(Instant::now());
        } else {
            // (The headset is off: the server is told, or it would hold the body under an old head.)
            if last.is_some_and(|at| at.elapsed() > Duration::from_millis(500)) {
                link.place(None, [None, None]);
                last = None;
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }
}
