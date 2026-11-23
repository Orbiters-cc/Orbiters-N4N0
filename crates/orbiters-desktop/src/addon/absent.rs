//! What stands in the add-on's place in a build without it. It drives nothing, listens to nobody's keyboard, keeps no
//! journal and no map, and reads none of what the add-on kept. What it does:
//!
//! - It says so in Settings, to an account the server says has the add-on, asked as rarely as ever.
//! - A client added to it on this computer before (its keys are there, and the person has it on) still finds its address:
//!   the front door answers there that it is not installed ([`super::front_door::closed`]). No keys, or off: nothing
//!   listens, and no keys are ever made here.
//! - What the clients have of it can be looked at and taken away from Settings, never added. A port that moved, or keys
//!   the person had made anew, are the only things told to the clients that have it.

use super::front_door::clients::{Change, Client, Registrations, Wanted};
use super::front_door::closed::Closed;
use super::front_door::keys::Keys;
use super::front_door::{address_of, Server};
use super::host::Host;
use super::shown::{Command, Part, Status};
use super::{AddOn, Published, ASK_EVERY, PROOF_LASTS};
use orbiters_core::features::Grant;
use orbiters_i18n::tr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often it looks whether it is on.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// How soon keys that could not be read, or a port that could not be taken, are tried again.
const TRY_AGAIN: Duration = Duration::from_secs(10);

struct Inner {
    generation: Option<u64>,
    grant: Grant,
    open: Option<(Server, Keys)>,
    /// The last try to open, and what came of it.
    tried: Option<Instant>,
    problem: Option<String>,
    keys_unreadable: bool,
}

pub struct Absent {
    host: Arc<dyn Host>,
    keys_file: PathBuf,
    clients: Arc<Registrations>,
    inner: Mutex<Inner>,
    asking: AtomicBool,
    /// Bumped with every change of account: an answer for an older one is dropped.
    asked_for: AtomicU64,
    published: Published,
    over: AtomicBool,
}

impl Absent {
    /// The real one: the keys' file in the settings folder, and the real clients.
    pub fn start(host: Arc<dyn Host>, published: Published) -> Arc<dyn AddOn> {
        let absent = Self::new(host, Keys::file(), Registrations::real(Box::new(|_, _| {})), published);
        absent.follow();
        Arc::new(absent)
    }

    fn new(host: Arc<dyn Host>, keys_file: PathBuf, clients: Arc<Registrations>, published: Published) -> Arc<Self> {
        Arc::new(Self {
            host,
            keys_file,
            clients,
            inner: Mutex::new(Inner { generation: None, grant: Grant::new(ASK_EVERY, PROOF_LASTS), open: None, tried: None, problem: None, keys_unreadable: false }),
            asking: AtomicBool::new(false),
            asked_for: AtomicU64::new(0),
            published,
            over: AtomicBool::new(false),
        })
    }

    fn follow(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        let _ = std::thread::Builder::new().name("addon-absent".into()).spawn(move || loop {
            let Some(me) = weak.upgrade().filter(|me| !me.over.load(Ordering::Relaxed)) else { break };
            me.tick();
            drop(me);
            std::thread::sleep(LOOK_EVERY);
        });
    }

    fn tick(self: &Arc<Self>) {
        let authority = self.host.authority();
        let ask = {
            let mut inner = self.inner.lock().unwrap();
            if inner.generation != authority.generation {
                inner.generation = authority.generation;
                inner.grant.forget();
                self.asked_for.fetch_add(1, Ordering::Relaxed);
            }
            authority.generation.is_some() && inner.grant.due(Instant::now()) && !self.asking.swap(true, Ordering::Relaxed)
        };
        if ask {
            let (me, asked_for) = (self.clone(), self.asked_for.load(Ordering::Relaxed));
            let spawned = std::thread::Builder::new().name("addon-grant".into()).spawn(move || {
                let answer = me.host.confirm_grant();
                if me.asked_for.load(Ordering::Relaxed) == asked_for {
                    me.inner.lock().unwrap().grant.answered(&answer, Instant::now());
                }
                me.asking.store(false, Ordering::Relaxed);
            });
            if spawned.is_err() {
                self.asking.store(false, Ordering::Relaxed);
            }
        }
        let moved = {
            let mut inner = self.inner.lock().unwrap();
            if !authority.enabled || self.over.load(Ordering::Relaxed) {
                // Off: closed, and nothing of it is a problem.
                inner.open = None;
                inner.tried = None;
                inner.problem = None;
                inner.keys_unreadable = false;
                None
            } else if inner.open.is_none() && inner.tried.is_none_or(|t| t.elapsed() >= TRY_AGAIN) {
                self.open(&mut inner)
            } else {
                None
            }
        };
        if let Some(wanted) = moved {
            // A client that has it and knows another port is told; nobody else is.
            self.clients.repair(wanted);
        }
        self.publish();
    }

    /// Opens the door at the address clients were given, when they were: the keys are there. What to tell the clients that
    /// have it, when the port had to move.
    fn open(&self, inner: &mut Inner) -> Option<Wanted> {
        inner.tried = Some(Instant::now());
        let mut keys = match Keys::load(&self.keys_file) {
            Ok(Some(keys)) => {
                inner.keys_unreadable = false;
                inner.problem = None;
                keys
            }
            // Never added to anything here: nothing to answer, and nothing is made.
            Ok(None) => {
                inner.keys_unreadable = false;
                inner.problem = None;
                return None;
            }
            Err(e) => {
                inner.keys_unreadable = true;
                inner.problem = Some(tr!("The bridge's keys could not be read ({error}), so it stays closed until they can be, or until you reset the token.", error = e));
                return None;
            }
        };
        let before = keys.port;
        let server = Server::start(Arc::new(Closed), keys.port, keys.token.clone()).or_else(|_| {
            // Something else has that port: another, kept for next time.
            let server = Server::start(Arc::new(Closed), 0, keys.token.clone())?;
            keys.port = server.port();
            if let Err(e) = keys.save(&self.keys_file) {
                eprintln!("the front door's port was not saved: {e}");
            }
            Ok::<Server, std::io::Error>(server)
        });
        match server {
            Ok(server) => {
                let wanted = (keys.port != before).then(|| Self::wanted_of(&keys, true));
                inner.open = Some((server, keys));
                wanted
            }
            Err(e) => {
                inner.problem = Some(tr!("The bridge could not listen: {error}", error = e));
                None
            }
        }
    }

    fn wanted_of(keys: &Keys, listening: bool) -> Wanted {
        Wanted { address: address_of(keys.port), token: keys.token.clone(), listening }
    }

    /// What a client's entry should say: `None` where none was ever given (no client is asked then).
    fn wanted(&self) -> Option<Wanted> {
        let open = self.inner.lock().unwrap().open.as_ref().map(|(_, keys)| Self::wanted_of(keys, true));
        open.or_else(|| Keys::load(&self.keys_file).ok().flatten().map(|keys| Self::wanted_of(&keys, false)))
    }

    fn close(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.open = None;
        inner.tried = None;
    }

    fn reset(&self) {
        if self.inner.lock().unwrap().open.is_some() {
            return;
        }
        match Keys::reset(&self.keys_file) {
            Ok((keys, _)) => {
                {
                    let mut inner = self.inner.lock().unwrap();
                    inner.keys_unreadable = false;
                    inner.problem = None;
                    inner.tried = None;
                }
                self.clients.repair(Self::wanted_of(&keys, false));
            }
            Err(e) => self.inner.lock().unwrap().problem = Some(tr!("The bridge's keys could not be reset: {error}", error = e)),
        }
    }

    fn publish(&self) {
        let allowed = self.host.authority().allowed;
        let status = {
            let inner = self.inner.lock().unwrap();
            Status {
                part: Part::NotIncluded,
                allowed,
                listening: inner.open.is_some(),
                problem: inner.problem.clone(),
                keys_unreadable: inner.keys_unreadable,
                ..Default::default()
            }
        };
        let status = if status.shown() { Status { clients: self.clients.statuses(), ..status } } else { status };
        (self.published)(status);
    }

    fn take_away(&self, client: Client) {
        // An entry is taken away whether or not the keys are still there to compare it with.
        let wanted = self.wanted().unwrap_or(Wanted { address: String::new(), token: String::new(), listening: false });
        self.clients.change(client, Change::Remove, wanted);
    }

    fn act(self: &Arc<Self>, command: Command) {
        match command {
            Command::Stop => {
                self.host.turn_off();
                self.close();
            }
            Command::Client { client, change: Change::Remove } => self.take_away(client),
            Command::CheckClients => {
                if let Some(wanted) = self.wanted() {
                    self.clients.check(wanted);
                }
            }
            Command::ResetToken => self.reset(),
            // Nothing to add to, pause, or allow: Settings offers none of them here, and an older window's press does nothing.
            Command::Client { change: Change::Add, .. } | Command::Pause | Command::Resume | Command::NewToken | Command::AllowScreenRecording => {}
        }
        self.tick();
    }
}

impl AddOn for Arc<Absent> {
    fn command(&self, command: Command) {
        self.act(command);
    }

    fn shutdown(&self) {
        self.over.store(true, Ordering::Relaxed);
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::super::front_door::clients::{ClientCli, Entry, Registration};
    use super::super::host::fake::Fake;
    use super::super::host::Authority;
    use super::*;

    /// An agent that keeps its one entry, and counts what it is asked.
    #[derive(Default)]
    struct Agent {
        entry: Mutex<Option<Entry>>,
        asked: Mutex<Vec<&'static str>>,
    }

    impl ClientCli for Agent {
        fn client(&self) -> Client {
            Client::ClaudeCode
        }
        fn installed(&self) -> bool {
            true
        }
        fn read(&self) -> Result<Option<Entry>, String> {
            self.asked.lock().unwrap().push("read");
            Ok(self.entry.lock().unwrap().clone())
        }
        fn add(&self, address: &str, token: &str) -> Result<(), String> {
            self.asked.lock().unwrap().push("add");
            *self.entry.lock().unwrap() = Some(Entry { address: Some(address.into()), token: Some(token.into()), ..Default::default() });
            Ok(())
        }
        fn remove(&self) -> Result<(), String> {
            self.asked.lock().unwrap().push("remove");
            *self.entry.lock().unwrap() = None;
            Ok(())
        }
    }

    struct Bench {
        dir: PathBuf,
        host: Arc<Fake>,
        agent: Arc<Agent>,
        shown: Arc<Mutex<Status>>,
        absent: Arc<Absent>,
    }

    fn bench(authority: Authority) -> Bench {
        let dir = std::env::temp_dir().join(format!("orbiters-absent-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let host = Arc::new(Fake::default());
        *host.authority.lock().unwrap() = authority;
        let agent = Arc::new(Agent::default());
        let shown: Arc<Mutex<Status>> = Arc::default();
        let to = shown.clone();
        let absent = Absent::new(host.clone(), dir.join("vrchat-bridge.dat"), Registrations::new(vec![agent.clone()], Box::new(|_, _| {})), Box::new(move |s| *to.lock().unwrap() = s));
        Bench { dir, host, agent, shown, absent }
    }

    impl Bench {
        fn shown(&self) -> Status {
            self.shown.lock().unwrap().clone()
        }
        fn port(&self) -> Option<u16> {
            self.absent.inner.lock().unwrap().open.as_ref().map(|(s, _)| s.port())
        }
        fn settled(&self, done: impl Fn(&Status) -> bool) -> Status {
            let until = Instant::now() + Duration::from_secs(20);
            loop {
                self.absent.tick();
                let shown = self.shown();
                if done(&shown) {
                    return shown;
                }
                assert!(Instant::now() < until, "{shown:?}");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            self.absent.shutdown();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    const SIGNED_OUT: Authority = Authority { generation: None, allowed: false, enabled: false };

    /// A first start, whatever an old settings file says: nothing listens, no keys are made, no agent's program is run, and
    /// an account without it sees no card.
    #[test]
    fn a_fresh_computer_has_no_trace_of_it() {
        for enabled in [false, true] {
            let b = bench(Authority { enabled, ..SIGNED_OUT });
            for _ in 0..3 {
                b.absent.tick();
            }
            assert_eq!((b.port(), b.dir.join("vrchat-bridge.dat").exists()), (None, false), "on: {enabled}");
            let shown = b.shown();
            assert!(!shown.shown() && shown.part == Part::NotIncluded && !shown.allowed, "{shown:?}");
            // Even a press an older window makes adds nothing.
            for command in [Command::CheckClients, Command::Client { client: Client::ClaudeCode, change: Change::Add }, Command::NewToken, Command::Pause, Command::Resume, Command::AllowScreenRecording] {
                b.absent.command(command);
            }
            std::thread::sleep(Duration::from_millis(50));
            assert!(b.agent.asked.lock().unwrap().is_empty(), "no agent's program was run");
            assert!(b.host.asked.lock().unwrap().is_empty(), "signed out: the server is not asked");
            assert!(!b.dir.join("vrchat-bridge.dat").exists());
        }
    }

    /// The account that has it is told that this build has none; asked once, not again at each look.
    #[test]
    fn an_account_that_has_it_is_told_it_is_not_included() {
        let b = bench(Authority { generation: Some(1), allowed: false, enabled: false });
        let shown = b.settled(|s| s.allowed);
        assert!(shown.shown() && !shown.listening && shown.clients.iter().all(|c| c.registration == Registration::Unknown));
        for _ in 0..5 {
            b.absent.tick();
        }
        assert_eq!(b.host.asked.lock().unwrap().iter().filter(|a| *a == "confirm_grant").count(), 1);
        // Another account is asked for anew, and an answer for the last one counts no more.
        *b.host.grant.lock().unwrap() = Some(false);
        *b.host.authority.lock().unwrap() = Authority { generation: Some(2), allowed: false, enabled: false };
        let until = Instant::now() + Duration::from_secs(20);
        while b.host.asked.lock().unwrap().iter().filter(|a| *a == "confirm_grant").count() < 2 {
            assert!(Instant::now() < until);
            b.absent.tick();
            std::thread::sleep(Duration::from_millis(10));
        }
        b.absent.tick();
        assert!(!b.shown().shown());
    }

    /// A computer it was on: the address the agents know answers at once, whoever is signed in; the keys, the agents' entries
    /// and their settings are as they were. Stop closes it, and turns it off.
    #[test]
    fn an_agent_added_before_still_finds_its_address_until_it_is_turned_off() {
        let b = bench(Authority { enabled: true, ..SIGNED_OUT });
        let file = b.dir.join("vrchat-bridge.dat");
        // A port that is free: the one a client was given.
        let port = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
        Keys { port, token: "t0ken".into() }.save(&file).unwrap();
        let before = std::fs::read(&file).unwrap();
        b.absent.tick();
        assert_eq!(b.port(), Some(port));
        assert!(b.shown().listening && b.shown().shown() && !b.shown().allowed && b.shown().token.is_none());
        assert_eq!(std::fs::read(&file).unwrap(), before, "its keys are left as they are");
        std::thread::sleep(Duration::from_millis(50));
        assert!(b.agent.asked.lock().unwrap().is_empty(), "a start runs no agent's program");
        // Settings looks at the agents, and takes it away from one.
        *b.agent.entry.lock().unwrap() = Some(Entry { address: Some(address_of(port)), token: Some("t0ken".into()), ..Default::default() });
        b.absent.command(Command::CheckClients);
        let shown = b.settled(|s| s.clients.iter().any(|c| c.registration == Registration::Added && !c.busy));
        assert_eq!(shown.clients.len(), 1);
        b.absent.command(Command::Client { client: Client::ClaudeCode, change: Change::Remove });
        b.settled(|s| s.clients.iter().any(|c| c.registration == Registration::NotAdded && !c.busy));
        assert!(b.agent.entry.lock().unwrap().is_none() && !b.agent.asked.lock().unwrap().contains(&"add"));
        b.absent.command(Command::Stop);
        assert_eq!((b.port(), b.shown().listening, b.host.authority().enabled), (None, false, false));
        assert!(!b.shown().shown(), "nothing is left of it to show");
        assert!(file.exists(), "the keys stay for when it is there again");
    }

    /// The port taken meanwhile: another, kept, and only the agents that have it are told.
    #[test]
    fn a_port_that_moved_is_told_to_the_agents_that_have_it() {
        let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = taken.local_addr().unwrap().port();
        for has_it in [true, false] {
            let b = bench(Authority { enabled: true, ..SIGNED_OUT });
            let file = b.dir.join("vrchat-bridge.dat");
            Keys { port, token: "t0ken".into() }.save(&file).unwrap();
            if has_it {
                *b.agent.entry.lock().unwrap() = Some(Entry { address: Some(address_of(port)), token: Some("t0ken".into()), ..Default::default() });
            }
            b.absent.tick();
            let moved = b.port().expect("it answers on another");
            assert_ne!(moved, port);
            assert_eq!(Keys::load(&file).unwrap(), Some(Keys { port: moved, token: "t0ken".into() }));
            b.settled(|s| s.clients.iter().all(|c| c.registration == if has_it { Registration::Added } else { Registration::NotAdded } && !c.busy));
            let entry = b.agent.entry.lock().unwrap().clone();
            assert_eq!(entry.and_then(|e| e.address), has_it.then(|| address_of(moved)));
        }
    }

    /// Keys that cannot be read are never replaced by themselves; the person's reset keeps them aside.
    #[test]
    fn unreadable_keys_are_said_and_reset_only_by_the_person() {
        let b = bench(Authority { enabled: true, ..SIGNED_OUT });
        let file = b.dir.join("vrchat-bridge.dat");
        std::fs::write(&file, b"sealed by another user").unwrap();
        b.absent.tick();
        let shown = b.shown();
        assert!(shown.keys_unreadable && shown.problem.is_some() && shown.shown() && !shown.listening);
        assert_eq!(std::fs::read(&file).unwrap(), b"sealed by another user");
        b.absent.command(Command::ResetToken);
        assert!(b.port().is_some() && !b.shown().keys_unreadable && b.shown().problem.is_none());
        assert!(std::fs::read_dir(&b.dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains(".unreadable-")), "kept aside");
    }

    /// The app quitting closes it, and nothing opens it again.
    #[test]
    fn the_app_quitting_closes_it() {
        let b = bench(Authority { enabled: true, ..SIGNED_OUT });
        Keys { port: 0, token: "t0ken".into() }.save(&b.dir.join("vrchat-bridge.dat")).unwrap();
        b.absent.tick();
        assert!(b.port().is_some());
        b.absent.shutdown();
        b.absent.tick();
        assert_eq!(b.port(), None);
    }
}
