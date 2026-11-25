//! What stands in the add-on's place in a build without it. It drives nothing, listens to nobody's keyboard, keeps no
//! journal and no map, and reads none of what the add-on kept. What it does:
//!
//! - It says so in Settings, to an account the server says has the add-on (the app's own word).
//! - A client added to it on this computer before (its keys are there, and the person has it on) still finds its address:
//!   the front door answers there that it is not installed ([`super::front_door::closed`]). No keys, or off: nothing
//!   listens, and no keys are ever made here.
//! - What the clients have of it can be looked at and taken away from Settings, never added. A port that moved, or keys
//!   the person had made anew, are the only things told to the clients that have it.

use super::front_door::clients::{Change, Client, Registrations, Wanted};
use super::front_door::closed::Closed;
use super::front_door::keys::Keys;
use super::front_door::{address_of, Server};
use super::host::{Host, Standing};
use super::shown::{Command, Part, Status};
use super::{AddOn, Published};
use orbiters_i18n::tr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often it looks whether it is on.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// How soon keys that could not be read, or a port that could not be taken, are tried again.
const TRY_AGAIN: Duration = Duration::from_secs(10);

struct Inner {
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
            inner: Mutex::new(Inner { open: None, tried: None, problem: None, keys_unreadable: false }),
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
        // Something else has that port: another, kept for next time before anything says it. One that could not be kept is
        // given to nobody: the next start would not have it.
        let server = match Server::start(Arc::new(Closed), keys.port, keys.token.clone()) {
            Ok(server) => Ok((server, false)),
            Err(_) => Server::start(Arc::new(Closed), 0, keys.token.clone()).map_err(|e| tr!("The bridge could not listen: {error}", error = e)).and_then(|server| {
                keys.port = server.port();
                keys.save(&self.keys_file).map_err(|e| tr!("The bridge's address could not be kept ({error}), so it stays closed until it can be.", error = e))?;
                Ok((server, true))
            }),
        };
        match server {
            Ok((server, moved)) => {
                let wanted = moved.then(|| Self::wanted_of(&keys, true));
                inner.open = Some((server, keys));
                wanted
            }
            Err(problem) => {
                inner.problem = Some(problem);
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
        // Only where they are there and cannot be read, as seen here: never a way to make keys there are none of.
        if !self.inner.lock().unwrap().keys_unreadable || Keys::load(&self.keys_file).is_ok() {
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
                saved: self.keys_file.exists(),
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
                // The app turned the setting off before it said so.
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
            // The app's own, which it does itself.
            Command::Permission { .. } | Command::Answer { .. } => {}
        }
        self.tick();
    }
}

impl AddOn for Arc<Absent> {
    fn command(&self, command: Command, _word: Standing) {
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

    const SIGNED_OUT: Authority = Authority { revision: 0, epoch: None, allowed: false, asked: false, enabled: false, paused: false };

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
                b.absent.command(command, Standing::default());
            }
            std::thread::sleep(Duration::from_millis(50));
            assert!(b.agent.asked.lock().unwrap().is_empty(), "no agent's program was run");
            assert!(b.host.asked.lock().unwrap().is_empty(), "signed out: the server is not asked");
            assert!(!b.dir.join("vrchat-bridge.dat").exists());
        }
    }

    /// The account that has it is told that this build has none, by the app's own word; another is not.
    #[test]
    fn an_account_that_has_it_is_told_it_is_not_included() {
        let b = bench(Authority { epoch: Some(1), allowed: true, asked: true, enabled: false, ..SIGNED_OUT });
        b.absent.tick();
        let shown = b.shown();
        assert!(shown.shown() && !shown.listening && shown.clients.iter().all(|c| c.registration == Registration::Unknown));
        *b.host.authority.lock().unwrap() = Authority { epoch: Some(2), allowed: false, asked: true, enabled: false, ..SIGNED_OUT };
        b.absent.tick();
        assert!(!b.shown().shown());
        assert!(b.host.asked.lock().unwrap().is_empty(), "nothing else is asked of the app");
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
        b.absent.command(Command::CheckClients, Standing::default());
        let shown = b.settled(|s| s.clients.iter().any(|c| c.registration == Registration::Added && !c.busy));
        assert_eq!(shown.clients.len(), 1);
        b.absent.command(Command::Client { client: Client::ClaudeCode, change: Change::Remove }, Standing::default());
        b.settled(|s| s.clients.iter().any(|c| c.registration == Registration::NotAdded && !c.busy));
        assert!(b.agent.entry.lock().unwrap().is_none() && !b.agent.asked.lock().unwrap().contains(&"add"));
        // The app turns the setting off, then says so.
        b.host.authority.lock().unwrap().enabled = false;
        b.absent.command(Command::Stop, Standing::default());
        assert_eq!((b.port(), b.shown().listening), (None, false));
        assert!(b.shown().shown() && b.shown().saved, "its keys are still here: what a client has of it can be looked at and taken away");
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

    /// Off since before this start, whoever is signed in: what a client still has of it can be looked at and taken away.
    #[test]
    fn off_an_entry_of_before_can_still_be_taken_away() {
        let b = bench(SIGNED_OUT);
        Keys { port: 40123, token: "t0ken".into() }.save(&b.dir.join("vrchat-bridge.dat")).unwrap();
        *b.agent.entry.lock().unwrap() = Some(Entry { address: Some(address_of(40123)), token: Some("t0ken".into()), ..Default::default() });
        b.absent.tick();
        assert!(b.shown().shown() && b.port().is_none() && b.agent.asked.lock().unwrap().is_empty(), "a start runs no agent's program");
        b.absent.command(Command::CheckClients, Standing::default());
        b.settled(|s| s.clients.iter().any(|c| c.has_it() && !c.busy));
        b.absent.command(Command::Client { client: Client::ClaudeCode, change: Change::Remove }, Standing::default());
        b.settled(|s| s.clients.iter().any(|c| c.registration == Registration::NotAdded && !c.busy));
        assert!(b.agent.entry.lock().unwrap().is_none() && !b.agent.asked.lock().unwrap().contains(&"add"));
    }

    /// The port taken, and the new one not to be kept: nothing listens on it, no agent is told of it, and it is said. Once it
    /// can be kept, it opens.
    #[test]
    fn an_address_that_could_not_be_kept_is_never_given_to_an_agent() {
        let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = taken.local_addr().unwrap().port();
        let b = bench(Authority { enabled: true, ..SIGNED_OUT });
        let file = b.dir.join("vrchat-bridge.dat");
        Keys { port, token: "t0ken".into() }.save(&file).unwrap();
        let before = std::fs::read(&file).unwrap();
        *b.agent.entry.lock().unwrap() = Some(Entry { address: Some(address_of(port)), token: Some("t0ken".into()), ..Default::default() });
        // A folder where the file's new text would be written: it cannot be.
        let mut perms = std::fs::metadata(&file).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&file, perms.clone()).unwrap();
        b.absent.tick();
        let kept = std::fs::read(&file).unwrap() == before;
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        std::fs::set_permissions(&file, perms).unwrap();
        // (Where a read-only file can be written over all the same, there is nothing to see here.)
        if kept {
            assert_eq!((b.port(), b.shown().listening), (None, false));
            assert!(b.shown().problem.is_some() && b.shown().shown());
            std::thread::sleep(Duration::from_millis(50));
            assert!(b.agent.asked.lock().unwrap().is_empty(), "no agent is told");
            b.absent.inner.lock().unwrap().tried = None;
            b.absent.tick();
            let moved = b.port().expect("it can be kept now");
            assert_eq!(Keys::load(&file).unwrap().map(|k| k.port), Some(moved));
            b.settled(|s| s.clients.iter().any(|c| c.registration == Registration::Added && !c.busy));
            assert_eq!(b.agent.entry.lock().unwrap().clone().and_then(|e| e.address), Some(address_of(moved)));
        }
    }

    /// A press that has nothing to reset makes nothing.
    #[test]
    fn a_reset_where_nothing_is_unreadable_does_nothing() {
        let b = bench(Authority { enabled: true, ..SIGNED_OUT });
        b.absent.tick();
        b.absent.command(Command::ResetToken, Standing::default());
        assert!(!b.dir.join("vrchat-bridge.dat").exists(), "no keys are made where there were none");
        Keys { port: 0, token: "t0ken".into() }.save(&b.dir.join("vrchat-bridge.dat")).unwrap();
        b.absent.command(Command::ResetToken, Standing::default());
        assert_eq!(Keys::load(&b.dir.join("vrchat-bridge.dat")).unwrap().unwrap().token, "t0ken");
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
        b.absent.command(Command::ResetToken, Standing::default());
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
