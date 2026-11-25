//! The front door as the app keeps it, whether or not there is an add-on behind it: the address agents' clients are given, its token,
//! and what each client has of them.
//!
//! - While the add-on runs and is open, it answers there, and clients can be added to it.
//! - Where there is none, a client added before (its keys are on this computer, and the person has it on) still finds its
//!   address, and is told why nothing answers. No keys, or off: nothing listens, and no keys are ever made. What the clients
//!   have of it can be looked at and taken away, never added. A port that moved, or keys the person had made anew, are the only
//!   things told to the clients that have it.

use orbiters_addon::front_door::behind::{Behind, Who};
use orbiters_addon::front_door::clients::{Change, Client, Registrations, Wanted};
use orbiters_addon::front_door::keys::{Keys, FIRST_PORT};
use orbiters_addon::front_door::{address_of, Server};
use orbiters_addon::shown::Status;
use orbiters_i18n::tr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How soon keys that could not be read, or a port that could not be taken, are tried again.
const TRY_AGAIN: Duration = Duration::from_secs(10);

/// Who the door is open for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum For {
    /// The add-on, which answers.
    AddOn,
    /// Those who were given it before: nothing answers but why.
    Before,
    Nobody,
}

struct Open {
    server: Server,
    keys: Keys,
    to: For,
}

#[derive(Default)]
struct Inner {
    open: Option<Open>,
    /// The last try to open that did not, and for whom.
    tried: Option<(Instant, For)>,
    problem: Option<String>,
    keys_unreadable: bool,
}

pub struct Door {
    keys_file: PathBuf,
    clients: Arc<Registrations>,
    who: Arc<Who>,
    inner: Mutex<Inner>,
    /// Around every first creation or change of the keys' file: an opening and a registration never make two different ones.
    making: Mutex<()>,
}

impl Door {
    pub fn new(keys_file: PathBuf, clients: Arc<Registrations>, who: Who) -> Self {
        Self { keys_file, clients, who: Arc::new(who), inner: Mutex::default(), making: Mutex::new(()) }
    }

    fn wanted_of(keys: &Keys, listening: bool) -> Wanted {
        Wanted { address: address_of(keys.port), token: keys.token.clone(), listening }
    }

    /// Open for `to`, or closed. What its clients have is put right when it moved or is there again.
    pub fn keep(&self, to: For) {
        let moved = {
            let mut inner = self.inner.lock().unwrap();
            if inner.open.as_ref().map_or(For::Nobody, |o| o.to) == to {
                return;
            }
            let reopens = inner.open.is_some();
            if to == For::Nobody {
                // Closed, and nothing of it is a problem.
                *inner = Inner::default();
                None
            } else if let (true, Some(open)) = (reopens, inner.open.as_mut()) {
                // The same address, and another behind it.
                open.to = to;
                (to == For::AddOn).then(|| Self::wanted_of(&open.keys, true))
            } else if inner.tried.is_none_or(|(at, tried)| tried != to || at.elapsed() >= TRY_AGAIN) {
                self.open(&mut inner, to)
            } else {
                None
            }
        };
        if let Some(wanted) = moved {
            // Those that have it are told; nobody else is.
            self.clients.repair(wanted);
        }
    }

    /// Opens the door at the address clients were given, when they were. What to tell those that have it.
    fn open(&self, inner: &mut Inner, to: For) -> Option<Wanted> {
        inner.tried = Some((Instant::now(), to));
        let loaded = {
            let _one = self.making.lock().unwrap();
            // Keys are made for an add-on that answers, and for nothing else.
            if to == For::AddOn { Keys::load_or_create(&self.keys_file).map(Some) } else { Keys::load(&self.keys_file) }
        };
        let mut keys = match loaded {
            Ok(Some(keys)) => {
                inner.keys_unreadable = false;
                inner.problem = None;
                keys
            }
            Ok(None) => {
                inner.keys_unreadable = false;
                inner.problem = None;
                return None;
            }
            Err(e) => {
                // Tried again (the computer unlocked, the file written whole); Settings offers a reset.
                inner.keys_unreadable = true;
                inner.problem = Some(tr!("The bridge's keys could not be read ({error}), so it stays closed until they can be, or until you reset the token.", error = e));
                return None;
            }
        };
        let who = self.who.clone();
        let answers = Arc::new(Behind::new(Box::new(move || who())));
        // Something else has that port: another, kept for next time before anything says it. One that could not be kept is given
        // to nobody: the next start would not have it.
        let server = match Server::start(answers.clone(), keys.port, keys.token.clone()) {
            Ok(server) => Ok((server, false)),
            Err(_) => Server::start(answers, 0, keys.token.clone()).map_err(|e| tr!("The bridge could not listen: {error}", error = e)).and_then(|server| {
                keys.port = server.port();
                keys.save(&self.keys_file).map_err(|e| tr!("The bridge's address could not be kept ({error}), so it stays closed until it can be.", error = e))?;
                Ok((server, true))
            }),
        };
        match server {
            Ok((server, moved)) => {
                let wanted = (moved || to == For::AddOn).then(|| Self::wanted_of(&keys, true));
                inner.open = Some(Open { server, keys, to });
                inner.tried = None;
                wanted
            }
            Err(problem) => {
                inner.problem = Some(problem);
                None
            }
        }
    }

    /// What a client's entry should say. Where nothing answers, what was given before, and `None` where nothing ever was.
    fn wanted(&self) -> Option<Wanted> {
        let open = self.inner.lock().unwrap().open.as_ref().map(|o| Self::wanted_of(&o.keys, true));
        open.or_else(|| Keys::load(&self.keys_file).ok().flatten().map(|keys| Self::wanted_of(&keys, false)))
    }

    fn for_add_on(&self) -> bool {
        self.inner.lock().unwrap().open.as_ref().is_some_and(|o| o.to == For::AddOn)
    }

    pub fn change(&self, client: Client, change: Change) {
        // An entry is taken away whether or not the keys are still there to compare it with; it is made only where it would be
        // answered.
        let none = Wanted { address: String::new(), token: String::new(), listening: false };
        match change {
            Change::Remove => self.clients.change(client, change, self.wanted().unwrap_or(none)),
            Change::Add if self.for_add_on() => {
                if let Some(wanted) = self.wanted() {
                    self.clients.change(client, change, wanted);
                }
            }
            Change::Add => {}
        }
    }

    pub fn check(&self) {
        if let Some(wanted) = self.wanted() {
            self.clients.check(wanted);
        }
    }

    /// A new token, while the add-on answers: only one that was kept takes the old one's place, and the door opens anew with it.
    pub fn new_token(&self) {
        if !self.for_add_on() {
            return;
        }
        let _one = self.making.lock().unwrap();
        let made = Keys::load(&self.keys_file).and_then(|keys| {
            let keys = Keys { token: Keys::new_token(), ..keys.unwrap_or(Keys { port: FIRST_PORT, token: String::new() }) };
            keys.save(&self.keys_file)
        });
        let mut inner = self.inner.lock().unwrap();
        match made {
            // Closed: whoever was connected with the old one is gone. Opened again at the next look.
            Ok(()) => *inner = Inner::default(),
            Err(e) => inner.problem = Some(tr!("The bridge's keys could not be read ({error}), so it stays closed until they can be.", error = e)),
        }
    }

    /// Keys that are there and cannot be read are kept aside, and others made: never a way to make keys where there are none.
    pub fn reset(&self) {
        let _one = self.making.lock().unwrap();
        if !self.inner.lock().unwrap().keys_unreadable || Keys::load(&self.keys_file).is_ok() {
            return;
        }
        match Keys::reset(&self.keys_file) {
            Ok((keys, _)) => {
                *self.inner.lock().unwrap() = Inner::default();
                self.clients.repair(Self::wanted_of(&keys, false));
            }
            Err(e) => self.inner.lock().unwrap().problem = Some(tr!("The bridge's keys could not be reset: {error}", error = e)),
        }
    }

    /// Tells `status` what it shows of the door.
    pub fn status(&self, status: &mut Status) {
        {
            let inner = self.inner.lock().unwrap();
            status.listening = inner.open.is_some();
            status.keys_unreadable = inner.keys_unreadable;
            status.saved = self.keys_file.exists();
            if let Some(problem) = &inner.problem {
                status.problem = Some(problem.clone());
            }
            // Settings shows them to give to a client: where one would be answered.
            if let Some(open) = inner.open.as_ref().filter(|o| o.to == For::AddOn && status.allowed) {
                status.address = Some(address_of(open.server.port()));
                status.token = Some(open.keys.token.clone());
            }
        }
        if status.shown() {
            status.clients = self.clients.statuses();
        }
    }

    #[cfg(test)]
    pub fn port(&self) -> Option<u16> {
        self.inner.lock().unwrap().open.as_ref().map(|o| o.server.port())
    }
}
