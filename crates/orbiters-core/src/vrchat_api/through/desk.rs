//! The signed-in computer's side: what another of the member's computers asks, made with this one's session and limits. A read
//! waits behind this computer's own; the same read asked twice is made once; an action is done once.
//!
//! It trusts nothing it is told: a request goes by the list, a picture's address by its own look at it, the rest of an answer to
//! the device and the account it was for. Every answer leaves by [`Desk::leaves`], which gives none that carries a session.
//!
//! Of an action, "not done" ([`Said::Not`]) is said only while nothing of it can have been handed to VRChat; whatever happens
//! after that moment, it is done, under way or unknown ([`Said::Became`]).

use super::carry::{frame, Message, Next, Photo, Said, Want, Why, PART, VERSION};
use super::deed::{Deed, Made};
use super::rules;
pub use super::rules::Names;
use super::wall::{carries_a_session, is_picture, Served};
use super::{Asked, Ledger, Outcome, Rule, Turn};
use crate::locks::*;
use crate::vrchat_api::{Client, ClientLock, Error, Form, Held as Leaving, Result, BASE};
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// A question is answered within this, if only with "under way" (the link gives one up after 20 s).
const ANSWER_IN: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 10_000 });
/// How often the ledger's old answers go ([`Desk::sweep`]), and how soon again where that could not be written.
const SWEEP_EVERY: Duration = Duration::from_secs(3600);
const SWEEP_AGAIN: Duration = Duration::from_secs(60);
/// Questions of the other computers answered at once at most, all together and of one: the others' keep their places.
const SEATS: usize = 12;
const SEATS_OF_ONE: usize = 4;
/// Requests under way for the other computers at most, all together: what is read and what is done, each from its first step
/// to its last (a picture on its way is one).
const UNDER_WAY: usize = 8;
/// Of these, for one of them.
const OF_ONE: usize = 2;
/// A press that found no place has the next one: that computer's reads wait so long after it asked.
const PRESS_WAITS: Duration = Duration::from_secs(1);
/// An answer too long for one reply is held this long for its parts.
const HELD_FOR: Duration = Duration::from_secs(90);
const HELD_MOST: usize = 16;
const HELD_ALL: usize = 32 * 1024 * 1024;
/// A picture sent with an action at most, as this app sends one itself.
pub const PHOTO_MOST: u64 = 10 * 1024 * 1024;

/// What the desk needs of whoever keeps it, for one question.
pub trait Room: Send + Sync {
    /// Why the asking computer is not answered (one of this member's, sharing on, and known to be so now: none). Asked before
    /// and after everything.
    fn refuses(&self) -> Option<Why>;
    /// Another number whenever the person changed what the asking computer may do here: what was asked before a "stop" does not
    /// go after an "allow again".
    fn permission(&self) -> u64 {
        0
    }
    /// Whether nobody is signed in here as `me` for certain: not a sign-in on its way back, or being renewed.
    fn signed_out(&self, me: &str) -> bool;
    /// Whether the person lets that computer act here, and not only read. Sharing the sign-in includes it: nobody is asked
    /// before the first action. A question for that has its one place here: until it is answered, the reason it is not done.
    fn lets_act(&self) -> Option<Why> {
        None
    }
    /// The bytes of a picture that computer lends.
    fn fetch(&self, photo: &Photo) -> Option<Vec<u8>>;
    /// A picture this computer holds already.
    fn held_picture(&self, me: &str, url: &str) -> Option<Vec<u8>>;
    /// The friends' list of the account `me` as this computer has it now; none while it has not read it.
    fn home(&self, me: &str) -> Option<Vec<u8>>;
    /// Something is done for it: said the moment before it goes ([`Outcome::Running`]), so that nothing is done unseen, and by
    /// the same `line` again once it is known what became of it ([`refused`]: nothing after all). What is not written
    /// down is not sent: why it is not ([`Why::Unwritten`], [`Why::Unread`]).
    fn did(&self, line: &str, what: What, names: &Names, outcome: &Outcome) -> std::result::Result<(), Why>;
}

/// What is done for another computer, as the person is told.
#[derive(Clone, Copy, Debug)]
pub enum What<'a> {
    Deed(&'a Deed),
    /// One of the account's saved messages is written over, for the words of an invitation; whatever becomes of that one.
    Words,
}

/// Whether nothing was changed: it did not go, or VRChat said no.
pub fn refused(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Never | Outcome::Done { status: 400.., .. })
}

type Answer = std::result::Result<(u16, Arc<Vec<u8>>), Why>;

/// A read under way, and those who wait for it.
struct Read {
    answer: Mutex<Option<Answer>>,
    bell: Condvar,
}

/// Who has a request under way.
#[derive(Default)]
struct Places {
    taken: Vec<String>,
    /// The computers whose press found none, and when.
    pressed: HashMap<String, Instant>,
}

/// One question's seat, given back when it is answered.
pub struct Seat(Arc<Desk>, String);
impl Drop for Seat {
    fn drop(&mut self) {
        let mut seats = self.0.seats.locked();
        if let Some(at) = seats.iter().position(|d| *d == self.1) {
            seats.swap_remove(at);
        }
    }
}

/// One request's place, given back when it is over.
struct Place(Arc<Desk>, String);
impl Drop for Place {
    fn drop(&mut self) {
        let mut places = self.0.places.locked();
        if let Some(at) = places.taken.iter().position(|d| *d == self.1) {
            places.taken.swap_remove(at);
        }
    }
}

struct Held {
    device: String,
    me: String,
    at: Instant,
    body: Arc<Vec<u8>>,
    /// The session it was looked through for ([`mark`]): once for each, not for every part.
    clear_of: [u8; 32],
}

/// Which session `values` are, without them.
fn mark(values: &[String]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    for value in values {
        hash.update((value.len() as u64).to_be_bytes());
        hash.update(value.as_bytes());
    }
    hash.finalize().into()
}

/// A reply before it leaves ([`Desk::leaves`]).
enum Out {
    Say(Said),
    Answer(u16, Arc<Vec<u8>>),
    /// What follows `from` of the answer held as `token`.
    Rest { token: String, from: usize, body: Arc<Vec<u8>> },
}

fn not(why: Why) -> Out {
    Out::Say(Said::Not { why })
}

/// The list of what was done, and every limit on what is: one for a file in the process ([`Desk::of`]).
pub struct Desk {
    ledger: Mutex<Ledger>,
    seats: Mutex<Vec<String>>,
    reads: Mutex<HashMap<String, Arc<Read>>>,
    held: Mutex<HashMap<String, Held>>,
    places: Mutex<Places>,
    /// What its words for a sign-in and a permission are made with ([`Desk::word`]): none of an earlier run fits.
    own: String,
    swept: Mutex<Instant>,
}

impl Desk {
    pub fn new(ledger: Ledger) -> Arc<Desk> {
        Arc::new(Desk { ledger: Mutex::new(ledger), seats: Mutex::default(), reads: Mutex::default(), held: Mutex::default(), places: Mutex::default(), own: super::carry::random_id().unwrap_or_default(), swept: Mutex::new(Instant::now()) })
    }

    /// The desk whose ledger is `file`: the same one for as long as anybody has it, an action still under way included. Whoever
    /// takes over from another writes no older list over the newer, and shares its limits. `lock`: [`super::alone`]'s.
    pub fn of(file: std::path::PathBuf, lock: std::path::PathBuf) -> Arc<Desk> {
        static DESKS: Mutex<std::collections::BTreeMap<std::path::PathBuf, std::sync::Weak<Desk>>> = Mutex::new(std::collections::BTreeMap::new());
        let mut desks = DESKS.locked();
        desks.retain(|_, d| d.strong_count() > 0);
        if let Some(desk) = desks.get(&file).and_then(std::sync::Weak::upgrade) {
            return desk;
        }
        let desk = Desk::new(Ledger::with(Some(file.clone()), Some(lock)));
        desks.insert(file, Arc::downgrade(&desk));
        desk
    }

    /// The words for `since` that `device` is given with an action's number ([`Next::since`]).
    fn word(&self, device: &str, since: Since) -> String {
        use sha2::{Digest, Sha256};
        let hash = Sha256::digest(format!("{} {device} {} {}", self.own, since.session, since.permission)); // i18n: not shown (a key)
        hash[..8].iter().map(|b| format!("{b:02x}")).collect()
    }

    /// A seat for one more question of `device`, if there is one.
    pub fn seat(self: &Arc<Self>, device: &str) -> Option<Seat> {
        let mut seats = self.seats.locked();
        if seats.len() >= SEATS || seats.iter().filter(|d| *d == device).count() >= SEATS_OF_ONE {
            return None;
        }
        seats.push(device.into());
        Some(Seat(self.clone(), device.into()))
    }

    /// Everything of a computer that was removed.
    pub fn forget(&self, device: &str) {
        self.let_go(|d| d != device);
        self.ledger.locked().forget(device);
    }

    /// The ledger's old answers go, once an hour; sooner again where the disk did not take it. It may write to the disk: called
    /// with nothing else locked.
    pub fn sweep(&self) {
        let since = self.swept.locked().elapsed();
        if since < SWEEP_AGAIN {
            return;
        }
        let mut ledger = self.ledger.locked();
        if since >= SWEEP_EVERY || ledger.behind() {
            *self.swept.locked() = Instant::now();
            ledger.fade(crate::diagnostics::now_ms() as i64);
        }
    }

    /// The answers held for their parts go: every one past its time, and those of a computer that is not `served` any more.
    /// Nothing is written.
    pub fn let_go(&self, served: impl Fn(&str) -> bool) {
        self.held.locked().retain(|_, h| h.at.elapsed() < HELD_FOR && served(&h.device));
    }

    /// The reply to `message` of `device`, which came when it was `since`. Waits (a few seconds at most): never on the link's own
    /// thread.
    pub fn answer(self: &Arc<Self>, device: &str, message: &[u8], since: Since, client: &Arc<ClientLock>, room: &Arc<dyn Room>) -> Vec<u8> {
        let before = client.locked_as("through_check").session_values();
        let (me, out, acts) = self.reply(device, message, since, client, room);
        let now = client.locked_as("through_check").session_values();
        // Removed or switched off while it was made, or while the client was waited for: it is not given. Asked last.
        let out = match room.refuses() {
            // Its use ends with these words over there ([`Why::ends`]): not for a moment's gap here.
            None if matches!(&out, Out::Say(Said::Not { why: Why::SignedOut })) && !room.signed_out(&me) => not(Why::Unavailable),
            None => out,
            Some(why) => {
                self.let_go(|d| d != device);
                // What was handed to VRChat is not taken back by it: only that it may have been done is said.
                match out {
                    Out::Say(Said::Not { .. }) => not(why),
                    _ if acts => Out::Say(Said::Became { outcome: Outcome::Unknown }),
                    _ => not(why),
                }
            }
        };
        self.leaves(device, &me, out, acts, &[&now[..], &before[..]])
    }

    /// The one way out to another computer: nothing passes that carries a session (`sessions`: this computer's own, as it is
    /// now and as it was when the question came), whatever was asked and wherever the answer is from. Of an action (`acts`)
    /// only the words are withheld, never what became of it.
    fn leaves(&self, device: &str, me: &str, out: Out, acts: bool, sessions: &[&[String]; 2]) -> Vec<u8> {
        let [now, before] = sessions.map(mark);
        let but = |bytes: &[u8], clear_of: Option<[u8; 32]>| (clear_of != Some(now) && carries_a_session(bytes, sessions[0])) || (before != now && clear_of != Some(before) && carries_a_session(bytes, sessions[1]));
        let carries = |bytes: &[u8]| but(bytes, None);
        let refused = match &out {
            Out::Answer(_, body) => carries(body),
            Out::Rest { token, body, .. } => {
                let refused = but(body, self.held.locked().get(token).map(|h| h.clear_of));
                if let Some(held) = self.held.locked().get_mut(token) {
                    held.clear_of = now;
                }
                refused
            }
            Out::Say(Said::Became { outcome: Outcome::Done { body, .. } }) => carries(body.as_bytes()),
            Out::Say(Said::Not { why: Why::Refused(_, words) }) => carries(words.as_bytes()),
            Out::Say(_) => false,
        };
        if refused {
            crate::log_warn!("VRChat: an answer for another of your devices held something of the sign-in: it was not given"); // i18n: not shown (the log)
            if let Out::Rest { token, .. } = &out {
                self.held.locked().remove(token);
            }
            return match out {
                Out::Answer(status, _) if acts => frame(&Said::Answer { status, size: 0, token: String::new() }, &[]),
                Out::Say(Said::Became { outcome: Outcome::Done { status, .. } }) => frame(&Said::Became { outcome: Outcome::Done { status, body: String::new() } }, &[]),
                Out::Say(Said::Not { why: Why::Refused(status, _) }) => frame(&Said::Not { why: Why::Refused(status, String::new()) }, &[]),
                _ => frame(&Said::Not { why: Why::NotAllowed }, &[]),
            };
        }
        match out {
            Out::Say(said) => frame(&said, &[]),
            Out::Answer(status, body) => self.said(device, me, status, body, now),
            Out::Rest { token, from, body } => {
                let to = body.len().min(from.saturating_add(PART));
                frame(&Said::Answer { status: 200, size: body.len() as u64, token }, &body[from..to])
            }
        }
    }

    /// The account a question is for, what is said to it, and whether it was to do something.
    fn reply(self: &Arc<Self>, device: &str, message: &[u8], since: Since, client: &Arc<ClientLock>, room: &Arc<dyn Room>) -> (String, Out, bool) {
        // Its version first: the rest may be of words not known here.
        let version = serde_json::from_slice::<serde_json::Value>(message).ok().and_then(|m| m["v"].as_u64());
        if version != Some(VERSION as u64) {
            return (String::new(), Out::Say(Said::Version { v: VERSION }), false);
        }
        let Ok(Message { me, want, .. }) = serde_json::from_slice::<Message>(message) else { return (String::new(), not(Why::NotAllowed), false) };
        if let Some(why) = room.refuses() {
            return (me, not(why), false);
        }
        let acts = matches!(want, Want::Act { .. });
        let out = match want {
            Want::Acts => {
                let mut ledger = self.ledger.locked();
                match ledger.next(device) {
                    Some((next, mark)) => Out::Answer(200, Arc::new(serde_json::to_vec(&Next { next, mark: mark.into(), since: self.word(device, since) }).unwrap_or_default())),
                    None => not(Why::Unwritten),
                }
            }
            // An action's outcome is said whoever is signed in by now: it was done, or not.
            Want::Became { id } => Out::Say(Said::Became { outcome: self.ledger.locked().ask(device, &id, crate::diagnostics::now_ms() as i64) }),
            Want::More { token, from } => match own(client, &me) {
                Err(why) => not(why),
                Ok(()) => self.more(device, &me, token, from),
            },
            Want::Home => match own(client, &me) {
                Err(why) => not(why),
                Ok(()) => match room.home(&me) {
                    Some(list) => Out::Answer(200, Arc::new(list)),
                    None => not(Why::Unavailable),
                },
            },
            Want::Picture { url } => match (own(client, &me), Served::of(&url)) {
                (Err(why), _) => not(why),
                (_, None) => not(Why::NotAllowed),
                (_, Some(served)) => match room.held_picture(&me, &served.url).filter(|bytes| is_picture(bytes)) {
                    Some(bytes) => Out::Answer(200, Arc::new(bytes)),
                    None => self.read(device, format!("picture {}", served.url), client, &me, move |c| c.behind(|c| c.picture_for(served)).map(|bytes| (200, bytes))), // i18n: not shown (a key)
                },
            },
            Want::Do { asked, fresh } => match (own(client, &me), asked.rule(&me)) {
                (Err(why), _) => not(why),
                (_, None) => not(Why::NotAllowed),
                (_, Some(rule)) => {
                    let Asked { path, .. } = asked;
                    // Never joined to one that may be answered from what is kept.
                    let key = if fresh { format!("fresh {path}") } else { path.clone() }; // i18n: not shown (a key)
                    self.read(device, key, client, &me, move |c| c.behind(|c| c.read_for(rule, &path, fresh)))
                }
            },
            // `me` is the account signed in here by now, and the request this computer's own making.
            Want::Act { id, since: word, deed, photo } => match own(client, &me) {
                Err(why) => not(why),
                // Pressed before the person here signed out and in, or stopped and allowed it again. (One that is known already
                // says what became of it.)
                Ok(()) if word != self.word(device, since) => match self.ledger.locked().ask(device, &id, crate::diagnostics::now_ms() as i64) {
                    Outcome::Never => not(Why::Unavailable),
                    outcome => Out::Say(Said::Became { outcome }),
                },
                Ok(()) if !deed.is_right(&me, photo.is_some()) => not(Why::NotAllowed),
                Ok(()) => match room.lets_act() {
                    Some(why) => not(why),
                    None => self.act(device, id, deed, photo, &me, since, client, room),
                },
            },
        };
        (me, out, acts)
    }

    /// A place for one more request of `device`, if there is one; a press before any read.
    fn place(self: &Arc<Self>, device: &str, press: bool) -> Option<Place> {
        let mut places = self.places.locked();
        let full = places.taken.len() >= UNDER_WAY || places.taken.iter().filter(|d| *d == device).count() >= OF_ONE;
        if press && full {
            places.pressed.insert(device.into(), Instant::now());
        }
        if full || !press && places.pressed.get(device).is_some_and(|at| at.elapsed() < PRESS_WAITS) {
            return None;
        }
        if press {
            places.pressed.remove(device);
        }
        places.taken.push(device.into());
        Some(Place(self.clone(), device.into()))
    }

    /// An answer as a reply, its rest held for its parts. Only of [`Desk::leaves`].
    fn said(&self, device: &str, me: &str, status: u16, body: Arc<Vec<u8>>, clear_of: [u8; 32]) -> Vec<u8> {
        let size = body.len() as u64;
        if body.len() <= PART {
            return frame(&Said::Answer { status, size, token: String::new() }, &body);
        }
        let Some(token) = super::carry::random_id() else { return frame(&Said::Not { why: Why::Unavailable }, &[]) };
        let reply = frame(&Said::Answer { status, size, token: token.clone() }, &body[..PART]);
        let mut held = self.held.locked();
        held.retain(|_, h| h.at.elapsed() < HELD_FOR);
        while held.len() >= HELD_MOST || (!held.is_empty() && held.values().map(|h| h.body.len()).sum::<usize>() + body.len() > HELD_ALL) {
            let Some(oldest) = held.iter().min_by_key(|(_, h)| h.at).map(|(k, _)| k.clone()) else { break };
            held.remove(&oldest);
        }
        held.insert(token, Held { device: device.into(), me: me.into(), at: Instant::now(), body, clear_of });
        reply
    }

    fn more(&self, device: &str, me: &str, token: String, from: u64) -> Out {
        let held = self.held.locked().get(&token).filter(|h| h.device == device && h.me == me && h.at.elapsed() < HELD_FOR).map(|h| h.body.clone());
        match (held, usize::try_from(from)) {
            (Some(body), Ok(from)) if from < body.len() => Out::Rest { token, from, body },
            _ => not(Why::Gone),
        }
    }

    /// One read, by `key`: joined when it is under way for anybody, made on a thread of its own otherwise.
    fn read(self: &Arc<Self>, device: &str, key: String, client: &Arc<ClientLock>, me: &str, work: impl FnOnce(&mut Client) -> Result<(u16, Vec<u8>)> + Send + 'static) -> Out {
        let key = format!("{me} {key}");
        let read = {
            let mut reads = self.reads.locked();
            match reads.get(&key) {
                Some(read) => read.clone(),
                None => {
                    let Some(place) = self.place(device, false) else { return not(Why::Busy) };
                    let read = Arc::new(Read { answer: Mutex::default(), bell: Condvar::new() });
                    reads.insert(key.clone(), read.clone());
                    let (desk, client, me, making, name) = (self.clone(), client.clone(), me.to_string(), read.clone(), key.clone());
                    let started = crate::threads::start("vrchat-through", move || {
                        // Whatever ends it, whoever waits is told and the next one makes it anew.
                        struct End(Arc<Desk>, Arc<Read>, String);
                        impl Drop for End {
                            fn drop(&mut self) {
                                self.0.reads.locked().remove(&self.2);
                                self.1.answer.locked().get_or_insert(Err(Why::Unavailable));
                                self.1.bell.notify_all();
                            }
                        }
                        let _place = place;
                        let end = End(desk, making, name);
                        let made = client.detached("through_read", |c| signed(c, &me), work);
                        *end.1.answer.locked() = Some(match made {
                            Ok((status, body)) => Ok((status, Arc::new(super::without_private(&body, &me)))),
                            Err(e) => Err(why(&e)),
                        });
                    });
                    if !started {
                        reads.remove(&key);
                        return not(Why::Unavailable);
                    }
                    read
                }
            }
        };
        let until = Instant::now() + ANSWER_IN;
        let mut answer = read.answer.locked();
        while answer.is_none() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Out::Say(Said::Became { outcome: Outcome::Running });
            }
            answer = read.bell.wait_timeout(answer, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        let answer = answer.clone();
        match answer {
            Some(Ok((status, body))) => Out::Answer(status, body),
            Some(Err(why)) => not(why),
            None => not(Why::Unavailable),
        }
    }

    /// Something a person pressed on `device`: its place, then its line in the ledger, then all the rest of it. It is for the
    /// sign-in and the permission of `since`, and for none that follows them.
    #[allow(clippy::too_many_arguments)]
    fn act(self: &Arc<Self>, device: &str, id: String, deed: Deed, photo: Option<Photo>, me: &str, since: Since, client: &Arc<ClientLock>, room: &Arc<dyn Room>) -> Out {
        let Some(place) = self.place(device, true) else { return not(Why::Busy) };
        let digest = deed.digest(me, photo.as_ref().map(|p| p.hash.as_str()));
        let turn = self.ledger.locked().begin(device, &id, digest, crate::diagnostics::now_ms() as i64);
        match turn {
            Turn::Refused => return not(Why::NotAllowed),
            Turn::Unwritten => return not(Why::Unwritten),
            Turn::Unread => return not(Why::Unread),
            Turn::Enough => return not(Why::Enough),
            Turn::Before(Outcome::Done { status, body }) => return Out::Answer(status, Arc::new(body.into_bytes())),
            Turn::Before(outcome) => return Out::Say(Said::Became { outcome }),
            Turn::Go => {}
        }
        let (tx, rx) = std::sync::mpsc::sync_channel::<Went>(1);
        let (desk, from, asked, me, client, their_room) = (self.clone(), device.to_string(), id.clone(), me.to_string(), client.clone(), room.clone());
        let started = crate::threads::start("vrchat-through", move || {
            let _place = place;
            let mut acting = Acting { desk, device: from, id: asked, deed, names: Names::default(), room: their_room, over: false };
            let went = acting.goes(photo, &me, since, &client);
            acting.ends(&went);
            let _ = tx.try_send(went);
        });
        if !started {
            self.ledger.locked().undone(device, &id);
            return not(Why::Unavailable);
        }
        match rx.recv_timeout(ANSWER_IN) {
            Ok(Went::Answered(status, body)) => Out::Answer(status, Arc::new(body)),
            Ok(Went::Not(why)) => not(why),
            // Still under way, or nobody knows: the ledger says which.
            Ok(Went::Unknown) | Err(_) => Out::Say(Said::Became { outcome: self.ledger.locked().ask(device, &id, crate::diagnostics::now_ms() as i64) }),
        }
    }
}

/// The sign-in ([`Client`]'s version) and the permission ([`Room::permission`]) there were when a question came, before anything
/// was waited for.
#[derive(Clone, Copy)]
pub struct Since {
    pub session: u64,
    pub permission: u64,
}

/// How an action went.
enum Went {
    /// VRChat answered, if only with a no.
    Answered(u16, Vec<u8>),
    /// Certain: nothing of it was handed to VRChat.
    Not(Why),
    Unknown,
}

/// The way out of an action's requests: each is in the person's list before it goes, and asked about for the last time then.
struct Way<'a> {
    room: &'a dyn Room,
    line: &'a str,
    deed: &'a Deed,
    names: Names,
    permission: u64,
    /// Why one did not go.
    stopped: std::cell::RefCell<Option<Why>>,
}

impl Way<'_> {
    /// Taken back meanwhile, if only for a moment, it does not go any more.
    fn open(&self) -> bool {
        let why = self.room.refuses().or_else(|| (self.room.permission() != self.permission).then_some(Why::Unavailable));
        let open = why.is_none();
        *self.stopped.borrow_mut() = why;
        open
    }

    fn goes(&self) -> bool {
        self.open() && self.written(self.room.did(self.line, What::Deed(self.deed), &self.names, &Outcome::Running)) && self.open()
    }

    /// What is not in the person's list is not done.
    fn written(&self, said: std::result::Result<(), Why>) -> bool {
        let written = said.is_ok();
        if let Err(why) = said {
            *self.stopped.borrow_mut() = Some(why);
        }
        written
    }

    fn words(&self, outcome: &Outcome) -> std::result::Result<(), Why> {
        self.room.did(&format!("{} words", self.line), What::Words, &Names::default(), outcome) // i18n: not shown (a key)
    }

    fn words_go(&self) -> bool {
        self.open() && self.written(self.words(&Outcome::Running)) && self.open()
    }
}

/// An action under way. However its thread ends, the ledger and the person's list have what became of it.
struct Acting {
    desk: Arc<Desk>,
    device: String,
    id: String,
    deed: Deed,
    names: Names,
    room: Arc<dyn Room>,
    over: bool,
}

impl Acting {
    /// Its picture, a look at whether it may be done, and the request.
    fn goes(&mut self, photo: Option<Photo>, me: &str, since: Since, client: &ClientLock) -> Went {
        let png = match photo {
            None => None,
            Some(photo) if photo.size > PHOTO_MOST => return Went::Not(Why::Photo),
            Some(photo) => match self.room.fetch(&photo).filter(|png| png.len() as u64 == photo.size && png.starts_with(crate::vrchat_api::social::PNG_SIGNATURE)) {
                Some(png) => Some(png),
                None => return Went::Not(Why::Photo),
            },
        };
        let mut way = Way { room: &*self.room, line: &self.id, deed: &self.deed, names: Names::default(), permission: since.permission, stopped: Default::default() };
        let mut went = None;
        // Signed out meanwhile, and in again: that is another sign-in, which nobody pressed this for. (From here on the client
        // sees to that itself.)
        let the_same = |c: &Client| signed(c, me).and_then(|()| if c.version == since.session { Ok(()) } else { Err(Error::Unauthorized) });
        let ran = client.detached("through_action", the_same, |c| {
            went = Some(c.behind(|c| Ok(match rules::look(c, me, &self.deed) {
                Err(why) => Went::Not(why),
                Ok(names) => {
                    way.names = names;
                    c.act_for(&self.deed, me, png, &way)
                }
            }))?);
            Ok(())
        });
        let stopped = way.stopped.into_inner();
        self.names = way.names;
        // Whatever the client says of itself after it: what was done was done.
        let went = went.unwrap_or_else(|| Went::Not(ran.err().map_or(Why::Unavailable, |e| why(&e))));
        match (went, stopped) {
            (Went::Not(_), Some(why)) => Went::Not(why),
            (Went::Answered(status, body), _) => Went::Answered(status, super::without_private(&body, me)),
            (went, _) => went,
        }
    }

    fn ends(&mut self, went: &Went) {
        self.over = true;
        let outcome = {
            let mut ledger = self.desk.ledger.locked();
            match went {
                Went::Answered(status, body) => {
                    ledger.finish(&self.device, &self.id, Some((*status, body)));
                    Outcome::Done { status: *status, body: String::new() }
                }
                Went::Not(_) => {
                    ledger.undone(&self.device, &self.id);
                    Outcome::Never
                }
                Went::Unknown => {
                    ledger.finish(&self.device, &self.id, None);
                    Outcome::Unknown
                }
            }
        };
        let _ = self.room.did(&self.id, What::Deed(&self.deed), &self.names, &outcome);
    }
}

impl Drop for Acting {
    fn drop(&mut self) {
        // Its thread panicked: how far it had come, nobody knows.
        if !self.over {
            self.ends(&Went::Unknown);
        }
    }
}

/// A session of this computer's own, of the account asked for: one that itself goes through another computer serves nobody.
fn signed(c: &Client, me: &str) -> Result<()> {
    if c.goes_through() || c.signed_in_user_id() != Some(me) { Err(Error::Unauthorized) } else { Ok(()) }
}

fn own(client: &ClientLock, me: &str) -> std::result::Result<(), Why> {
    signed(&client.locked_as("through_check"), me).map_err(|_| Why::SignedOut)
}

fn why(e: &Error) -> Why {
    match e {
        Error::RateLimited(wait) => Why::Wait(wait.as_secs().max(1)),
        Error::Refused(status, words) => Why::Refused(*status, words.clone()),
        Error::NotFound => Why::Refused(404, String::new()),
        Error::Unauthorized => Why::SignedOut,
        Error::Disabled => Why::Off,
        Error::MessagesWait(minutes) => Why::Words(*minutes),
        _ => Why::Unavailable,
    }
}

/// VRChat's refusals passed on as they are: the asking computer's client reads them as it would its own.
const AS_IT_IS: [u16; 16] = [400, 402, 403, 404, 405, 406, 409, 410, 412, 413, 415, 422, 423, 424, 428, 451];

impl Client {
    /// `f`, each turn it takes only once none of this computer's own requests waits for one of the kind.
    pub(crate) fn behind<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.yields = true;
        let result = f(self);
        self.yields = false;
        result
    }

    /// One read of the list for another computer: what VRChat said a moment ago, or asked now.
    fn read_for(&mut self, rule: &'static Rule, path: &str, fresh: bool) -> Result<(u16, Vec<u8>)> {
        self.authenticated()?;
        if let Some(body) = self.kept_answer(path, fresh_for(rule.family)).filter(|_| !fresh) {
            return Ok((200, body.as_ref().clone()));
        }
        let r = self.request_accepting(rule.family, "GET", format!("{BASE}{path}"), None, None, &AS_IT_IS)?;
        // The API speaks JSON: anything else is not VRChat's answer to this, and is not passed on.
        let json = serde_json::from_slice::<serde::de::IgnoredAny>(&r.body).is_ok();
        match r.status {
            200..=299 if !json => Err(Error::InvalidResponse),
            200..=299 => Ok((r.status, r.body)),
            status => Ok((status, if json { r.body } else { Vec::new() })),
        }
    }

    /// One action for another computer, as this one would do it: each request of it only by its `way`, once its turn has come.
    fn act_for(&mut self, deed: &Deed, me: &str, png: Option<Vec<u8>>, way: &Way) -> Went {
        // Its words' place among the saved messages, theirs until it went.
        let mut _turn = None;
        let slot = match deed.words() {
            None => None,
            Some((kind, text)) => {
                _turn = Some(crate::vrchat_api::social::words_turn());
                match self.slot_saying(kind, text, Some(Box::new(|| let_out(way.words_go()))), &mut |outcome| drop(way.words(outcome))) {
                    Ok(slot) => Some(slot),
                    Err(e) => return Went::Not(why(&e)),
                }
            }
        };
        let Some(made) = deed.made(me, png.is_some(), slot) else { return Went::Not(Why::NotAllowed) };
        let (body, form) = match png {
            Some(bytes) => {
                let data = made.body.clone().unwrap_or_else(|| "{}".into());
                (None, Some(Form { fields: vec![("data", data)], file_field: "image", file_name: "image.png", mime: "image/png", bytes }))
            }
            None => (made.body.clone(), None),
        };
        self.one_for(&made, body, form, way)
    }

    fn one_for(&mut self, made: &Made, body: Option<String>, form: Option<Form>, way: &Way) -> Went {
        match self.request_with(made.family, made.method, format!("{BASE}{}", made.path), None, body, form, &AS_IT_IS, Some(Box::new(|| let_out(way.goes())))) {
            Ok(r) => Went::Answered(r.status, r.body),
            // It never left this computer.
            Err(e) if !self.went => Went::Not(why(&e)),
            // VRChat itself said no: known, and nothing to send again by itself, as a wait of this computer's own would be.
            Err(Error::RateLimited(_)) => Went::Answered(429, Vec::new()),
            Err(Error::NotFound) => Went::Answered(404, Vec::new()),
            Err(Error::Refused(status, words)) => Went::Answered(status, serde_json::json!({ "error": { "message": words } }).to_string().into_bytes()),
            // A connection that broke, a 5xx, the grant or the session over after it went: it may have been done, and what was
            // read before it answers nobody any more.
            Err(_) => {
                self.caches.locked().raw.clear();
                Went::Unknown
            }
        }
    }
}

fn let_out<'a>(goes: bool) -> Option<Box<dyn Leaving + 'a>> {
    goes.then(|| Box::new(()) as Box<dyn Leaving>)
}

/// How old an answer of VRChat's to this computer may be to do for the other one too: a second screen on the same page is no
/// second request.
fn fresh_for(family: &str) -> Duration {
    Duration::from_secs(match family {
        "instances" | "notifications" => 15,
        "auth" | "friends" | "users" => 60,
        _ => 5 * 60,
    })
}

#[cfg(test)]
mod tests {
    use super::super::carry::{pressed, Carried, Carrier};
    use super::super::deed_id;
    use super::*;
    use crate::vrchat_api::{Cookies, Gate, Limiter, Request, Response, Transport, User};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    const ME: &str = "usr_00000000-0000-4000-8000-000000000001";
    const YOU: &str = "usr_00000000-0000-4000-8000-000000000002";

    type Route = dyn Fn(&Request) -> Result<(u16, Vec<u8>)> + Send + Sync;
    struct VrChat {
        route: Box<Route>,
        seen: Arc<Mutex<Vec<String>>>,
    }
    impl Transport for VrChat {
        fn send(&self, r: Request) -> Result<Response> {
            assert_eq!(r.cookie, if r.url.starts_with(BASE) { "auth=kept-here" } else { "" }, "with this computer's own session, to VRChat's API alone");
            self.seen.locked().push(format!("{} {} {}", r.method, r.url.strip_prefix(BASE).unwrap_or(&r.url), r.body.clone().or(r.form.as_ref().map(|f| format!("{} + {}", f.fields[0].1, f.bytes.len()))).unwrap_or_default()).trim().to_string());
            (self.route)(&r).map(|(status, body)| Response { status, cookies: vec![], retry_after: (status == 429).then(|| "9".into()), location: (300..400).contains(&status).then(|| String::from_utf8(body.clone()).unwrap()), body })
        }
    }

    fn user() -> User {
        User { id: ME.into(), display_name: "Pebble".into(), ..Default::default() }
    }

    /// The signed-in computer: its client, and what VRChat saw.
    fn signed_in(route: impl Fn(&Request) -> Result<(u16, Vec<u8>)> + Send + Sync + 'static) -> (Arc<ClientLock>, Arc<Mutex<Vec<String>>>) {
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let mut c = Client::new(Arc::new(Gate::for_duration(Duration::from_secs(600))));
        c.store = None;
        c.recheck_delay = Duration::ZERO;
        c.limiter = Arc::new(Mutex::new(Limiter { unpaced: true, ..Default::default() }));
        c.cookies = Cookies { auth: "kept-here".into(), ..Default::default() };
        c.transport = Arc::new(VrChat { route: Box::new(route), seen: seen.clone() });
        c.set_user(Some(user()));
        (Arc::new(ClientLock::new(c)), seen)
    }

    /// The link between the two, in memory, with its faults.
    #[derive(Default)]
    struct Between {
        off: AtomicBool,
        /// This many replies are lost on their way back.
        lose: AtomicUsize,
        cut: AtomicBool,
        older: AtomicBool,
        /// This many questions for a part find the desk full.
        full: AtomicUsize,
        /// Every action finds it full, and how many did.
        busy: AtomicBool,
        turned_away: AtomicUsize,
        lent: Mutex<Option<Vec<u8>>>,
        /// What the person is told was done: no more of what was refused.
        list: Mutex<std::collections::BTreeMap<String, (bool, Outcome)>>,
        permission: std::sync::atomic::AtomicU64,
        /// Taken back while VRChat has it, and given again once that answer was withheld.
        passing: AtomicBool,
        /// Every action comes in a minute of its own.
        at_leisure: AtomicBool,
        /// The asking computer's own name among the devices.
        device: Mutex<String>,
        /// What the person does over there while a picture is on its way.
        meanwhile: Mutex<Option<Box<dyn Fn() + Send>>>,
        crossed: Mutex<Vec<Vec<u8>>>,
        /// Who asked what became of an action, each time.
        recovers: Mutex<Vec<String>>,
        /// From its first such question on, the asking computer is another device.
        renamed_as_it_asks: AtomicBool,
    }
    struct There(Arc<Between>);
    impl Room for There {
        fn refuses(&self) -> Option<Why> {
            self.0.off.load(Ordering::SeqCst).then_some(Why::Off)
        }
        fn signed_out(&self, _: &str) -> bool {
            true
        }
        fn permission(&self) -> u64 {
            self.0.permission.load(Ordering::SeqCst)
        }
        fn fetch(&self, _: &Photo) -> Option<Vec<u8>> {
            self.0.meanwhile.locked().iter().for_each(|f| f());
            self.0.lent.locked().clone()
        }
        fn held_picture(&self, me: &str, url: &str) -> Option<Vec<u8>> {
            (me == ME && url.contains("file_kept")).then(|| b"\x89PNG\r\n\x1a\nkept".to_vec())
        }
        fn home(&self, me: &str) -> Option<Vec<u8>> {
            (me == ME).then(|| b"the list".to_vec())
        }
        fn did(&self, line: &str, what: What, _: &Names, outcome: &Outcome) -> std::result::Result<(), Why> {
            let mut list = self.0.list.locked();
            if refused(outcome) {
                list.remove(line);
            } else {
                list.insert(line.into(), (matches!(what, What::Words), outcome.clone()));
            }
            Ok(())
        }
    }
    struct Link {
        desk: Arc<Desk>,
        client: Arc<ClientLock>,
        between: Arc<Between>,
    }
    /// The signed-in computer as it is, where nothing was changed for another one.
    fn now(client: &ClientLock) -> Since {
        Since { session: client.locked().version, permission: 0 }
    }
    impl Carrier for Link {
        fn who(&self) -> Option<String> {
            Some(self.between.device.locked().clone())
        }
        fn carry(&self, message: &[u8], _: Duration, still: &dyn Fn() -> bool) -> Carried {
            if !still() || self.between.cut.load(Ordering::SeqCst) {
                return Carried::NotSent;
            }
            if self.between.older.load(Ordering::SeqCst) {
                return Carried::Older;
            }
            if String::from_utf8_lossy(message).contains("more") && self.between.full.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok() {
                return Carried::Answer(frame(&Said::Not { why: Why::Busy }, &[]));
            }
            let device = self.between.device.locked().clone();
            let want = |word: &str| String::from_utf8_lossy(message).contains(&format!("\"w\":\"{word}\""));
            if want("became") {
                self.between.recovers.locked().push(device.clone());
                if self.between.renamed_as_it_asks.load(Ordering::SeqCst) {
                    *self.between.device.locked() = "started again".into();
                }
            }
            if want("act") && self.between.busy.load(Ordering::SeqCst) {
                self.between.turned_away.fetch_add(1, Ordering::SeqCst);
                return Carried::Answer(frame(&Said::Not { why: Why::Busy }, &[]));
            }
            if self.between.at_leisure.load(Ordering::SeqCst) {
                self.desk.ledger.locked().begun = Default::default();
            }
            let room: Arc<dyn Room> = Arc::new(There(self.between.clone()));
            let reply = self.desk.answer(&device, message, Since { permission: room.permission(), ..now(&self.client) }, &self.client, &room);
            self.between.crossed.locked().extend([message.to_vec(), reply.clone()]);
            if want("act") && self.between.passing.load(Ordering::SeqCst) {
                self.between.off.store(false, Ordering::SeqCst);
            }
            // (The number an action's id begins with is asked again when it is lost: a read like another.)
            if !want("acts") && self.between.lose.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok() {
                return Carried::Lost;
            }
            Carried::Answer(reply)
        }
        fn lend(&self, png: &[u8]) -> Option<Photo> {
            *self.between.lent.locked() = Some(png.to_vec());
            Some(Photo { hash: "a".into(), size: png.len() as u64 })
        }
        fn done_with(&self, _: &Photo) {
            *self.between.lent.locked() = None;
        }
    }

    fn two(route: impl Fn(&Request) -> Result<(u16, Vec<u8>)> + Send + Sync + 'static) -> (Client, Arc<Between>, Arc<ClientLock>, Arc<Mutex<Vec<String>>>) {
        let (client, seen) = signed_in(route);
        let between = Arc::new(Between::default());
        let link = Link { desk: Desk::new(Ledger::open(None)), client: client.clone(), between: between.clone() };
        let mut here = Client::through(Arc::new(Gate::for_duration(Duration::from_secs(600))), user(), Arc::new(link));
        here.limiter = Arc::new(Mutex::new(Limiter { unpaced: true, ..Default::default() }));
        (here, between, client, seen)
    }

    fn json(v: serde_json::Value) -> Result<(u16, Vec<u8>)> {
        Ok((200, v.to_string().into_bytes()))
    }

    #[test]
    fn a_computer_with_no_session_reads_through_the_one_that_has_it() {
        let (mut here, between, there, seen) = two(|r| match r.url.strip_prefix(BASE).unwrap() {
            "/auth/user" => json(serde_json::json!({ "id": ME, "displayName": "Pebble", "currentAvatar": "avtr_00000000-0000-4000-8000-000000000001", "obfuscatedEmail": "p***@x", "steamId": "76" })),
            path if path.starts_with("/users/") => json(serde_json::json!({ "id": YOU, "displayName": "Moss" })),
            _ => Ok((404, br#"{"error":{"message":"no such thing"}}"#.to_vec())),
        });
        assert!(here.signed_in() && here.goes_through() && !here.holds_session());
        assert_eq!(here.current_user().unwrap().display_name, "Pebble", "who is signed in there");
        assert!(here.signed_in() && !here.holds_session());
        assert_eq!(here.user(YOU).unwrap().display_name, "Moss");
        assert!(here.worn_avatar().is_ok());
        assert_eq!(here.world("wrld_00000000-0000-4000-8000-000000000001").unwrap_err(), Error::NotFound);
        // The same page there and here: one request.
        there.locked().user(YOU).unwrap();
        let asked = seen.locked().len();
        assert_eq!(here.user(YOU).unwrap().display_name, "Moss");
        assert_eq!(seen.locked().len(), asked, "what it read a moment ago does for both");
        // Nothing of the session or the account's private side crossed.
        for message in between.crossed.locked().iter() {
            let words = String::from_utf8_lossy(message);
            assert!(!words.contains("kept-here") && !words.contains("p***@x") && !words.contains("steamId"), "{words}");
        }
    }

    #[test]
    fn what_the_other_has_already_comes_without_a_request() {
        let (mut here, _, there, seen) = two(|_| panic!("nothing is asked of VRChat"));
        assert_eq!(here.home().unwrap(), b"the list");
        assert_eq!(here.image("https://api.vrchat.cloud/api/1/image/file_kept/1/256").unwrap(), b"\x89PNG\r\n\x1a\nkept", "a picture it has");
        assert_eq!(there.locked().home().unwrap_err(), Error::NotThrough);
        assert!(seen.locked().is_empty());
    }

    #[test]
    fn a_long_answer_comes_in_parts_and_a_picture_too() {
        let long: Vec<u8> = b"\x89PNG\r\n\x1a\n".iter().copied().chain((0..PART * 2 + 77).map(|i| (i % 251) as u8)).collect();
        let whole = long.clone();
        let (mut here, between, _, seen) = two(move |_| Ok((200, whole.clone())));
        assert!(here.image("https://api.vrchat.cloud/api/1/image/file_a/1/256").unwrap() == long);
        assert_eq!((seen.locked().len(), between.crossed.locked().len()), (1, 6), "one request, three replies");
        assert_eq!(here.image("https://example.com/a.png").unwrap_err(), Error::UnsafeUrl);
        // The desk full for a moment, in the middle of it: the rest is asked for again.
        between.full.store(5, Ordering::SeqCst);
        assert!(here.image("https://api.vrchat.cloud/api/1/image/file_b/1/256").unwrap() == long);
    }

    /// What the desk says to `want` of `device`, for the account `me`: whatever another computer may send it.
    fn told(desk: &Arc<Desk>, device: &str, me: &str, client: &Arc<ClientLock>, want: Want) -> (Said, Vec<u8>) {
        let message = serde_json::to_vec(&Message { v: VERSION, me: me.into(), want }).unwrap();
        let reply = desk.answer(device, &message, now(&client), client, &(Arc::new(There(Arc::default())) as Arc<dyn Room>));
        let (said, bytes) = super::super::carry::unframe(&reply).unwrap();
        (said, bytes.to_vec())
    }

    fn id(desk: &Desk, number: u64) -> String {
        deed_id((number, desk.ledger.locked().next("mac").unwrap().1)).unwrap()
    }

    fn get(path: &str) -> Want {
        Want::Do { asked: Asked::get(path), fresh: false }
    }

    /// Beside 0.3.18-nightly.17, which reads and does nothing: its words for a read are answered here, and it answers ours; what
    /// is pressed is "update it there", and never sent.
    #[test]
    fn the_first_version_reads_on_either_side() {
        struct First(Arc<Desk>, Arc<ClientLock>);
        impl Carrier for First {
            fn carry(&self, message: &[u8], _: Duration, _: &dyn Fn() -> bool) -> Carried {
                let v: serde_json::Value = serde_json::from_slice(message).unwrap();
                let (want, asked) = (&v["want"], &v["want"]["asked"]);
                // Its own words, as it wrote them itself.
                let reply = match (want["w"].as_str().unwrap(), &asked["method"], &asked["path"]) {
                    ("do", serde_json::Value::String(method), serde_json::Value::String(path)) => {
                        let theirs = format!(r#"{{"v":1,"me":"{ME}","want":{{"w":"do","asked":{{"method":"{method}","path":"{path}","pressed":false}}}}}}"#);
                        self.0.answer("mac", theirs.as_bytes(), now(&self.1), &self.1, &(Arc::new(There(Arc::default())) as Arc<dyn Room>))
                    }
                    ("picture" | "more" | "home", ..) => unreachable!(),
                    _ => [&31u32.to_be_bytes()[..], br#"{"s":"not","why":"not_allowed"}"#].concat(),
                };
                Carried::Answer(reply)
            }
            fn who(&self) -> Option<String> {
                None
            }
            fn lend(&self, _: &[u8]) -> Option<Photo> {
                None
            }
            fn done_with(&self, _: &Photo) {}
        }
        let (client, seen) = signed_in(|_| json(serde_json::json!({ "id": YOU, "displayName": "Moss" })));
        let first = First(Desk::new(Ledger::open(None)), client);
        let mut here = Client::through(Arc::new(Gate::for_duration(Duration::from_secs(600))), user(), Arc::new(first));
        here.limiter = Arc::new(Mutex::new(Limiter { unpaced: true, ..Default::default() }));
        assert_eq!(super::super::carry::afresh(|| here.user(YOU)).unwrap().display_name, "Moss");
        assert_eq!(here.acts_there(), Ok(false));
        assert!(pressed(|| here.boop(YOU, None)).is_err());
        assert!(seen.locked().iter().all(|s| s.starts_with("GET")));
    }

    /// Whatever a computer asks for, by whatever words: no answer holds the session.
    #[test]
    fn the_session_never_crosses() {
        const PNG: &[u8] = b"\x89PNG\r\n\x1a\nthe picture";
        let api = |path: &str| format!("{BASE}{path}");
        let (client, seen) = signed_in(move |r| match r.url.strip_prefix(BASE).unwrap_or(&r.url) {
            "/image/file_sent-on/1/256" => Ok((302, b"https://files.vrchat.cloud/a.png?Signature=x".to_vec())),
            "https://files.vrchat.cloud/a.png?Signature=x" => Ok((200, PNG.to_vec())),
            "/image/file_to-auth/1/256" => Ok((302, format!("{BASE}/auth").into_bytes())),
            "/image/file_words/1/256" => Ok((200, br#"{"ok":true}"#.to_vec())),
            "/image/file_picture-with-it/1/256" => Ok((200, [PNG, b" kept-here"].concat())),
            path if path.starts_with("/users/") => json(serde_json::json!({ "id": YOU, "displayName": "Moss", "note": "kept-here" })),
            _ => json(serde_json::json!({ "ok": true, "token": "kept-here" })),
        });
        let desk = Desk::new(Ledger::open(None));
        assert_eq!(told(&desk, "mac", ME, &client, Want::Picture { url: api("/image/file_sent-on/1/256") }).1, PNG);
        for url in ["/auth", "/auth/user", "/visits", "/image/../auth", "/image/%2e%2e/auth", "/file/file_a/../../auth", "/image/file_to-auth/1/256", "/image/file_words/1/256", "/image/file_picture-with-it/1/256"] {
            let (said, bytes) = told(&desk, "mac", ME, &client, Want::Picture { url: api(url) });
            assert!(matches!(said, Said::Not { .. }) && bytes.is_empty(), "{url}: {said:?}");
        }
        assert!(!seen.locked().iter().any(|s| s.contains("auth") && !s.contains("file_to-auth")), "not even asked: {:?}", seen.locked());
        let (said, bytes) = told(&desk, "mac", ME, &client, get(&format!("/users/{YOU}")));
        assert!(matches!(said, Said::Not { .. }) && bytes.is_empty(), "an answer that holds it, wherever it came from: {said:?}");
    }

    /// Stopped while an action waits for its turn: it never goes, and VRChat's refusal of one is not said to be a deed.
    #[test]
    fn an_action_stopped_while_it_waits_is_never_sent() {
        let (_, between, client, seen) = two(|_| Ok((403, b"{}".to_vec())));
        let limiter: Arc<Mutex<Limiter>> = Arc::default();
        client.locked().limiter = limiter.clone();
        let desk = Desk::new(Ledger::open(None));
        let room: Arc<dyn Room> = Arc::new(There(between.clone()));
        let (first, second) = (id(&desk, 1), id(&desk, 2));
        let boop = |id: &str| serde_json::to_vec(&Message { v: VERSION, me: ME.into(), want: Want::Act { id: id.into(), since: desk.word("mac", now(&client)), deed: Deed::Boop { user: YOU.into(), emoji: None }, photo: None } }).unwrap();
        limiter.locked().waiting.insert("invites", 1);
        desk.answer("mac", &boop(&first), now(&client), &client, &room);
        between.off.store(true, Ordering::SeqCst);
        limiter.locked().waiting.insert("invites", 0);
        let done = |id: &str| {
            let since = Instant::now();
            loop {
                let outcome = desk.ledger.locked().ask("mac", id, 0);
                if outcome != Outcome::Running {
                    return outcome;
                }
                assert!(since.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        assert_eq!((done(&first), seen.locked().len()), (Outcome::Never, 0));
        between.off.store(false, Ordering::SeqCst);
        desk.answer("mac", &boop(&second), now(&client), &client, &room);
        assert!(matches!(done(&second), Outcome::Done { status: 403, .. }));
        // The action's thread says what it did after the ledger has it, and gives its place back last.
        while !desk.places.locked().taken.is_empty() {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(between.list.locked().is_empty());
    }

    /// Removed while the desk waits for the client, its answer made already: it is not given.
    #[test]
    fn a_computer_removed_at_the_last_moment_is_given_nothing() {
        struct Leaving(Arc<ClientLock>, Arc<AtomicBool>);
        impl Room for Leaving {
            fn refuses(&self) -> Option<Why> {
                self.1.load(Ordering::SeqCst).then_some(Why::Off)
            }
            fn signed_out(&self, _: &str) -> bool {
                false
            }
            fn fetch(&self, _: &Photo) -> Option<Vec<u8>> {
                None
            }
            fn held_picture(&self, _: &str, _: &str) -> Option<Vec<u8>> {
                None
            }
            fn home(&self, _: &str) -> Option<Vec<u8>> {
                let (client, off, (tx, rx)) = (self.0.clone(), self.1.clone(), std::sync::mpsc::channel());
                std::thread::spawn(move || {
                    let _busy = client.locked();
                    tx.send(()).unwrap();
                    std::thread::sleep(Duration::from_millis(150));
                    off.store(true, Ordering::SeqCst);
                });
                rx.recv().unwrap();
                Some(b"[]".to_vec())
            }
            fn did(&self, _: &str, _: What, _: &Names, _: &Outcome) -> std::result::Result<(), Why> {
                Ok(())
            }
        }
        let (client, _) = signed_in(|_| panic!("nothing is asked of VRChat"));
        let room: Arc<dyn Room> = Arc::new(Leaving(client.clone(), Arc::default()));
        let message = serde_json::to_vec(&Message { v: VERSION, me: ME.into(), want: Want::Home }).unwrap();
        let reply = Desk::new(Ledger::open(None)).answer("mac", &message, now(&client), &client, &room);
        assert_eq!(super::super::carry::unframe(&reply).unwrap().0, Said::Not { why: Why::Off });
    }

    #[test]
    fn the_rest_of_an_answer_is_for_the_account_and_the_device_it_was_for() {
        let long = [&b"\x89PNG\r\n\x1a\n"[..], &vec![7; PART * 2]].concat();
        let (client, _) = signed_in(move |_| Ok((200, long.clone())));
        let desk = Desk::new(Ledger::open(None));
        let picture = || Want::Picture { url: format!("{BASE}/image/file_a/1/256") };
        let (Said::Answer { token, .. }, _) = told(&desk, "mac", ME, &client, picture()) else { panic!("an answer") };
        let more = |me: &str, device: &str| told(&desk, device, me, &client, Want::More { token: token.clone(), from: PART as u64 }).0;
        assert!(matches!(more(ME, "mac"), Said::Answer { .. }));
        assert!(matches!(more(YOU, "mac"), Said::Not { .. }), "another account");
        assert!(matches!(more(ME, "another"), Said::Not { .. }), "another device");
        client.locked().set_user(None);
        assert!(matches!(more(ME, "mac"), Said::Not { why: Why::SignedOut }), "signed out there meanwhile");
    }

    /// Two at most of one device under way: its other questions wait there, not in this computer's line.
    #[test]
    fn a_device_has_two_requests_under_way_at_most() {
        let (client, seen) = signed_in(|_| {
            std::thread::sleep(Duration::from_millis(900));
            json(serde_json::json!({ "id": YOU }))
        });
        let desk = Desk::new(Ledger::open(None));
        let said: Vec<Said> = (0..4).map(|i| told(&desk, "mac", ME, &client, get(&format!("/worlds/wrld_{i}"))).0).collect();
        assert_eq!(seen.locked().len(), 2, "{said:?}");
        assert_eq!(said[2..], [Said::Not { why: Why::Busy }, Said::Not { why: Why::Busy }]);
        assert!(!matches!(told(&desk, "another", ME, &client, get("/worlds/wrld_9")).0, Said::Not { .. }), "another device has its own");
    }

    /// The person's own pages, read turn by turn ([`crate::vrchat_api::Turns`]), against seven of another computer's requests.
    #[test]
    fn the_person_s_own_pages_go_first_too() {
        use crate::vrchat_api::{Asks as _, Turns};
        let (client, _) = signed_in(|_| json(serde_json::json!([])));
        client.locked().limiter = Arc::default();
        std::thread::scope(|scope| {
            for i in 0..7 {
                let client = &client;
                scope.spawn(move || client.detached("theirs", |_| Ok(()), |c| c.behind(|c| c.get("users", &format!("/users/{i}")).map(drop))));
            }
            std::thread::sleep(Duration::from_millis(100));
            let since = Instant::now();
            let mut turns = Turns::new(&client);
            for i in 0..4 {
                turns.ask(Some("users"), |c| c.get("users", &format!("/users/own{i}")).map(drop)).unwrap();
            }
            assert!(since.elapsed() < Duration::from_millis(5500), "{:?}", since.elapsed());
        });
    }

    #[test]
    fn a_press_is_done_once_whatever_is_lost_on_the_way() {
        let (mut here, between, _, seen) = two(|_| json(serde_json::json!({})));
        between.lose.store(1, Ordering::SeqCst);
        pressed(|| here.boop(YOU, None)).unwrap();
        between.lose.store(3, Ordering::SeqCst);
        pressed(|| here.request_invite(YOU)).unwrap();
        assert_eq!(*seen.locked(), [format!("POST /users/{YOU}/boop {{}}"), format!("POST /requestInvite/{YOU} {{}}")], "asked about, never sent again");
        assert_eq!(between.list.locked().len(), 2);
        // Every answer lost: nobody knows, and it is said so.
        between.lose.store(1_000_000, Ordering::SeqCst);
        assert_eq!(pressed(|| here.boop(YOU, None)).unwrap_err(), Error::OutcomeUnknown);
        assert_eq!(seen.locked().len(), 3);
        // Never left: certain.
        between.cut.store(true, Ordering::SeqCst);
        assert_eq!(pressed(|| here.boop(YOU, None)).unwrap_err(), Error::Unavailable);
        assert_eq!(seen.locked().len(), 3);
    }

    #[test]
    fn only_a_press_goes_through_and_only_what_is_listed() {
        let (mut here, _, _, seen) = two(|_| json(serde_json::json!({})));
        assert_eq!(here.boop(YOU, None).unwrap_err(), Error::NotThrough, "a rule or a flow");
        assert_eq!(pressed(|| here.create_file("a")).err(), Some(Error::NotThrough), "an upload");
        assert!(here.sign_in("a", "b").is_err());
        assert!(seen.locked().is_empty());
    }

    /// VRChat with a group of the account's own, the account's saved messages (`says`, by their place), and what was sent.
    fn vrchat(says: Arc<Mutex<Vec<String>>>) -> impl Fn(&Request) -> Result<(u16, Vec<u8>)> + Send + Sync + 'static {
        use serde_json::json as j;
        move |r| {
            let path = r.url.strip_prefix(BASE).unwrap();
            let path = path.split('?').next().unwrap();
            let saved = || says.locked().iter().enumerate().map(|(slot, text)| j!({ "slot": slot, "message": text, "canBeUpdated": true, "remainingCooldownMinutes": 0 })).collect::<Vec<_>>();
            let role = |id: &str, order: i64, rights: &[&str], two: bool| j!({ "id": id, "name": id, "description": "", "order": order, "permissions": rights, "defaultRole": false, "isManagementRole": false, "isSelfAssignable": false, "isAddedOnJoin": false, "requiresTwoFactor": two, "requiresPurchase": false });
            json(match (r.method, path) {
                ("GET", path) if path.starts_with("/message/") => j!(saved()),
                ("PUT", path) if path.starts_with("/message/") => {
                    let slot: usize = path.rsplit('/').next().unwrap().parse().unwrap();
                    says.locked()[slot] = serde_json::from_str::<serde_json::Value>(r.body.as_ref().unwrap()).unwrap()["message"].as_str().unwrap().into();
                    j!(saved())
                }
                // In this one the account may give roles, and no more.
                ("GET", "/groups/grp_b") => j!({ "id": "grp_b", "name": "Theirs", "ownerId": YOU, "roles": [role("grol_top", 1, &["group-roles-assign"], false), role("grol_a", 5, &[], false)],
                    "myMember": { "id": "gmem_b", "userId": ME, "groupId": "grp_b", "joinedAt": "2026-01-01T00:00:00Z", "roleIds": ["grol_top"], "mRoleIds": [], "permissions": ["group-roles-assign"], "membershipStatus": "member" } }),
                ("GET", "/groups/grp_a") => j!({ "id": "grp_a", "name": "Ours", "ownerId": ME, "roles": [role("grol_own", 0, &["*"], false), role("grol_mods", 3, &["group-bans-manage"], true), role("grol_a", 5, &[], false)],
                    "myMember": { "id": "gmem_a", "userId": ME, "groupId": "grp_a", "joinedAt": "2026-01-01T00:00:00Z", "roleIds": ["grol_own"], "mRoleIds": [], "permissions": ["*"], "membershipStatus": "member" } }),
                ("GET", "/groups/grp_a/permissions") => j!([{ "name": "group-members-viewall", "allowedToAdd": true }, { "name": "group-bans-manage", "allowedToAdd": true }, { "name": "group-something-new", "allowedToAdd": true, "isManagementPermission": true }]),
                ("GET", path) if path.contains("/members/") => j!({ "id": "gmem_y", "userId": YOU, "groupId": path.split('/').nth(2).unwrap(), "joinedAt": "2026-01-01T00:00:00Z", "roleIds": [], "mRoleIds": [], "user": { "displayName": "Moss" } }),
                _ => j!({}),
            })
        }
    }

    /// Every change this app's own client makes for a person has its name in [`Deed`]: one written another way stays behind.
    #[test]
    fn what_the_app_does_goes_through_as_the_app_does_it() {
        use crate::groups::{ArtSlot, PostDraft, RoleChange, RoleDraft, Visibility};
        use crate::launcher::{BannerChoice, ProfileEdit};
        use crate::vrchat_api::social::own_profile_body;
        use crate::vrchat_api::{CreateAccess, InstanceRegion, Leave};
        const WORLD: &str = "wrld_00000000-0000-4000-8000-000000000003";
        const AVATAR: &str = "avtr_00000000-0000-4000-8000-000000000004";
        const FILE: &str = "https://api.vrchat.cloud/api/1/file/file_a/1/file";
        let instance = format!("12345~private({YOU})~region(eu)~nonce(ab-1)");
        let place = format!("{WORLD}:{instance}");
        let (mut here, between, _, seen) = two(vrchat(Arc::new(Mutex::new(vec!["hi".into(); 12]))));
        let changes = || seen.locked().iter().filter(|s| !s.starts_with("GET") && !s.starts_with("PUT /message/")).count();
        // (More of them than anybody presses in a minute.)
        between.at_leisure.store(true, Ordering::SeqCst);
        let go = || -> Leave<'static> { Box::new(|| Some(Box::new(()))) };
        let banner = |choice, colour, custom: &str| own_profile_body(&ProfileEdit::Banner { choice, colour, custom: custom.into() }).unwrap();
        let role = RoleDraft { name: "Hosts".into(), description: "They host".into(), permissions: vec!["group-members-viewall".into()], ..Default::default() };
        let post = PostDraft { title: "Tonight".into(), text: "At nine".into(), visibility: Visibility::Group, role_ids: vec!["grol_a".into()], group_photo: true, ..Default::default() };
        let profile = [own_profile_body(&ProfileEdit::Bio("hello".into())).unwrap(), own_profile_body(&ProfileEdit::Picture(FILE.into())).unwrap(), own_profile_body(&ProfileEdit::Picture(String::new())).unwrap(), banner(BannerChoice::Colour, Some([1, 2, 255]), ""), banner(BannerChoice::Avatar, None, ""), banner(BannerChoice::Custom, None, FILE)];
        let mut sent = 0;
        // Whatever the empty answer is worth to the client: that VRChat was asked is what counts.
        let mut goes = |what: &str, done: &mut dyn FnMut(&mut Client)| {
            pressed(|| done(&mut here));
            sent += 1;
            assert_eq!(changes(), sent, "{what}: {:?}", seen.locked().last());
        };
        for body in &profile {
            goes(&body.to_string(), &mut |c| drop(c.update_own_profile(body)));
        }
        goes("status", &mut |c| drop(c.update_own_status(Some("join me"), Some("hi"))));
        goes("home world", &mut |c| drop(c.set_home_world(WORLD)));
        goes("wear", &mut |c| drop(c.select_avatar(AVATAR)));
        goes("favourite world", &mut |c| drop(c.add_world_favorite(WORLD, "worlds1")));
        goes("favourite avatar", &mut |c| drop(c.add_avatar_favorite(AVATAR, "avatars1")));
        goes("unfavourite", &mut |c| drop(c.remove_favorite("fvrt_a-1")));
        for access in [CreateAccess::Public, CreateAccess::FriendsPlus, CreateAccess::Friends, CreateAccess::InvitePlus, CreateAccess::Invite] {
            goes("instance", &mut |c| drop(c.create_instance(WORLD, access, InstanceRegion::Eu)));
        }
        goes("private instance", &mut |c| drop(c.create_private_instance(WORLD, "eu")));
        goes("invite self", &mut |c| drop(c.invite_self(WORLD, &instance)));
        goes("invite", &mut |c| drop(c.invite(YOU, &place, None)));
        goes("invite saying", &mut |c| c.invite_saying(YOU, &place, "come over", None).unwrap());
        goes("request saying", &mut |c| c.request_invite_with(YOU, "may I?", None).unwrap());
        goes("answer", &mut |c| c.answer_saying("not_a-1", false, "later").unwrap());
        goes("answer a request", &mut |c| c.answer_saying("not_a-1", true, "of course").unwrap());
        goes("hide", &mut |c| drop(c.hide_notification("not_a-1")));
        for emoji in ["default_heart", "file_a-1@2", "inv_a-1"] {
            goes(emoji, &mut |c| drop(c.boop(YOU, Some(emoji))));
        }
        goes("join group", &mut |c| drop(c.join_group("grp_a")));
        // (Its owner never leaves it; another one's does.)
        goes("leave group", &mut |c| assert!(c.leave_group("grp_b").is_ok()));
        goes("group art", &mut |c| drop(c.set_group_art("grp_a", ArtSlot::Banner, "file_a", go())));
        goes("give role", &mut |c| drop(c.set_member_role("grp_a", YOU, "grol_a", true, go())));
        goes("take role", &mut |c| drop(c.set_member_role("grp_a", YOU, "grol_a", false, go())));
        goes("new role", &mut |c| drop(c.create_role("grp_a", &role, go())));
        goes("change role", &mut |c| drop(c.update_role("grp_a", "grol_a", &RoleChange { name: Some("Hosts".into()), ..Default::default() }, go())));
        goes("delete role", &mut |c| drop(c.delete_role("grp_a", "grol_a", go())));
        goes("post", &mut |c| drop(c.create_post("grp_a", &post, go())));
        goes("delete post", &mut |c| { let _ = c.delete_post("grp_a", "not_a-1", go()); });
    }

    #[test]
    fn a_picture_goes_with_an_invite_and_is_looked_at_again_there() {
        let (mut here, between, _, seen) = two(|_| json(serde_json::json!({})));
        let mut png = crate::vrchat_api::social::PNG_SIGNATURE.to_vec();
        png.extend([1; 40]);
        pressed(|| here.request_invite_with_photo(YOU, None, png.clone())).unwrap();
        assert_eq!(*seen.locked(), [format!("POST /requestInvite/{YOU}/photo {{}} + 48")]);
        assert!(between.lent.locked().is_none(), "not lent any longer");
        let (client, _) = signed_in(|_| panic!("nothing is sent"));
        *between.lent.locked() = Some(b"not a picture".to_vec());
        let deed = Deed::RequestInvite { user: YOU.into(), words: None };
        let desk = Desk::new(Ledger::open(None));
        let message = serde_json::to_vec(&Message { v: VERSION, me: ME.into(), want: Want::Act { id: id(&desk, 1), since: desk.word("mac", now(&client)), deed, photo: Some(Photo { hash: "a".into(), size: 13 }) } }).unwrap();
        let room: Arc<dyn Room> = Arc::new(There(between.clone()));
        let reply = desk.answer("mac", &message, now(&client), &client, &room);
        assert_eq!(super::super::carry::unframe(&reply).unwrap().0, Said::Not { why: Why::Photo });
    }

    #[test]
    fn a_read_that_decides_a_change_is_asked_of_vrchat_now() {
        use super::super::carry::{afresh, is_pressed, pressed_if};
        let (mut here, _, _, seen) = two(|_| json(serde_json::json!({ "id": YOU, "displayName": "Moss" })));
        here.user(YOU).unwrap();
        here.user(YOU).unwrap();
        assert_eq!(seen.locked().len(), 1, "a page opened twice");
        afresh(|| here.user(YOU)).unwrap();
        assert_eq!(seen.locked().len(), 2);
        here.user(YOU).unwrap();
        assert_eq!(seen.locked().len(), 2, "and what it said does for the next page");
        assert!(!is_pressed() && pressed_if(true, is_pressed) && !pressed_if(false, is_pressed) && !is_pressed());
    }

    #[test]
    fn a_session_over_there_is_not_a_session_expired_here() {
        let (mut here, between, there, _) = two(|_| Ok((401, b"{}".to_vec())));
        assert_eq!(here.user(YOU).unwrap_err(), Error::Unavailable);
        assert!(!there.locked().signed_in(), "over there it is");
        assert!(here.signed_in() && here.ended_user().is_none());
        // Removed, or switched off.
        let (mut here, off, _, seen) = two(|_| json(serde_json::json!({ "id": YOU, "displayName": "Moss" })));
        off.off.store(true, Ordering::SeqCst);
        assert_eq!(here.user(YOU).unwrap_err(), Error::Unavailable);
        assert!(seen.locked().is_empty());
        drop(between);
        // An N4N0 from before this, over there.
        let (mut here, older, _, _) = two(|_| json(serde_json::json!({})));
        older.older.store(true, Ordering::SeqCst);
        assert_eq!(here.user(YOU).unwrap_err(), Error::OlderThere);
        assert_eq!(pressed(|| here.boop(YOU, None)).unwrap_err(), Error::OlderThere);
        // VRChat's pause is said with its length.
        let (mut here, _, _, _) = two(|_| Ok((429, vec![])));
        assert_eq!(here.user(YOU).unwrap_err(), Error::RateLimited(Duration::from_secs(9)));
        // To an action it is a no that is known: nothing to send again by itself after it.
        let (mut here, between, _, seen) = two(|_| Ok((429, vec![])));
        assert!(matches!(pressed(|| here.boop(YOU, None)), Err(Error::Refused(429, _))));
        assert_eq!((seen.locked().len(), between.list.locked().len()), (1, 0));
    }

    #[test]
    fn a_slow_read_asked_again_is_made_once() {
        let (mut here, _, _, seen) = two(|_| {
            std::thread::sleep(Duration::from_millis(800));
            json(serde_json::json!({ "id": YOU, "displayName": "Moss" }))
        });
        assert_eq!(here.user(YOU).unwrap().display_name, "Moss");
        assert_eq!(seen.locked().len(), 1);
    }

    #[test]
    fn the_person_s_own_requests_go_first() {
        let (_, _, there, _) = two(|_| json(serde_json::json!({})));
        let mut client = there.locked().snapshot();
        client.limiter = Arc::default();
        client.limiter.locked().waiting.insert("users", 1);
        let limiter = client.limiter.clone();
        let other = std::thread::spawn(move || client.behind(|c| c.pace("users")).map(|()| Instant::now()));
        std::thread::sleep(Duration::from_millis(300));
        let gone = Instant::now();
        limiter.locked().waiting.insert("users", 0);
        assert!(other.join().unwrap().unwrap() >= gone);
    }

    /// Shared no more while VRChat has the request already: what came of it is not told, and never called "not sent".
    #[test]
    fn sharing_that_ends_under_way_makes_nothing_unsent() {
        let off: Arc<Mutex<Option<Arc<Between>>>> = Arc::default();
        let at_vrchat = off.clone();
        let (mut here, between, _, seen) = two(move |_| {
            at_vrchat.locked().as_ref().unwrap().off.store(true, Ordering::SeqCst);
            json(serde_json::json!({}))
        });
        *off.locked() = Some(between.clone());
        assert_eq!(pressed(|| here.boop(YOU, None)).unwrap_err(), Error::OutcomeUnknown);
        assert_eq!((seen.locked().len(), between.list.locked().len()), (1, 1), "and it stands in the list there");
        // For a moment only: it is asked about again, as a lost answer is.
        between.passing.store(true, Ordering::SeqCst);
        between.off.store(false, Ordering::SeqCst);
        assert_eq!((pressed(|| here.boop(YOU, None)), seen.locked().len()), (Ok(()), 2));
    }

    /// Signed out here while the press waits for its turn over there, or there right before it goes: it does not go.
    #[test]
    fn a_press_does_not_outlive_its_sign_in() {
        let (mut here, between, _, seen) = two(|_| json(serde_json::json!({})));
        between.busy.store(true, Ordering::SeqCst);
        let gate = here.allowed.clone();
        let pressing = std::thread::spawn(move || pressed(|| here.boop(YOU, None)));
        while between.turned_away.load(Ordering::SeqCst) == 0 {
            std::thread::sleep(Duration::from_millis(2));
        }
        gate.revoke();
        between.busy.store(false, Ordering::SeqCst);
        assert_eq!((pressing.join().unwrap(), seen.locked().len()), (Err(Error::Disabled), 0));

        struct SlowToSay(Arc<ClientLock>, AtomicUsize);
        impl Room for SlowToSay {
            fn refuses(&self) -> Option<Why> {
                // The second time is the last look before it goes.
                if self.1.fetch_add(1, Ordering::SeqCst) == 1 {
                    self.0.locked().set_user(None);
                }
                None
            }
            fn signed_out(&self, _: &str) -> bool {
                true
            }
            fn fetch(&self, _: &Photo) -> Option<Vec<u8>> {
                None
            }
            fn held_picture(&self, _: &str, _: &str) -> Option<Vec<u8>> {
                None
            }
            fn home(&self, _: &str) -> Option<Vec<u8>> {
                None
            }
            fn did(&self, _: &str, _: What, _: &Names, _: &Outcome) -> std::result::Result<(), Why> {
                Ok(())
            }
        }
        let (client, seen) = signed_in(|_| json(serde_json::json!({})));
        let room: Arc<dyn Room> = Arc::new(SlowToSay(client.clone(), AtomicUsize::new(0)));
        let desk = Desk::new(Ledger::open(None));
        let want = Want::Act { id: id(&desk, 1), since: desk.word("mac", now(&client)), deed: Deed::Boop { user: YOU.into(), emoji: None }, photo: None };
        let message = serde_json::to_vec(&Message { v: VERSION, me: ME.into(), want }).unwrap();
        let reply = desk.answer("mac", &message, now(&client), &client, &room);
        assert_eq!(super::super::carry::unframe(&reply).unwrap().0, Said::Not { why: Why::SignedOut });
        assert!(seen.locked().is_empty());
    }

    /// Two invites at once, each with words no saved message has, and one place only that may change: each goes with its own.
    #[test]
    fn an_invite_says_the_words_that_were_chosen() {
        let says: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(vec!["hi".into(); 12]));
        let (told, sent) = (says.clone(), Arc::new(Mutex::new(Vec::new())));
        let (vrchat, at_vrchat) = (vrchat(says), sent.clone());
        let (here, _, there, _) = two(move |r| {
            if let Some(slot) = r.body.as_ref().filter(|_| r.url.contains("/requestInvite/")).and_then(|b| serde_json::from_str::<serde_json::Value>(b).unwrap()["requestSlot"].as_u64()) {
                std::thread::sleep(Duration::from_millis(30));
                at_vrchat.locked().push((r.url.rsplit('/').next().unwrap().to_string(), told.locked()[slot as usize].clone()));
            }
            vrchat(r)
        });
        let whom = |i: usize| format!("usr_00000000-0000-4000-8000-00000000001{i}");
        // One of them the person's own, at the computer that is signed in.
        let (mut first, mut own) = (here.snapshot(), there.locked().snapshot());
        std::thread::scope(|scope| {
            scope.spawn(|| pressed(|| first.request_invite_with(&whom(0), "words 0", None)).unwrap());
            scope.spawn(|| own.request_invite_with(&whom(1), "words 1", None).unwrap());
        });
        let mut sent = sent.locked().clone();
        sent.sort();
        assert_eq!(sent, [(whom(0), "words 0".to_string()), (whom(1), "words 1".to_string())]);
    }

    /// A saved message of the account's is written over: the person is told, whatever becomes of the invitation. With another
    /// text in it than the one written, nothing is sent.
    #[test]
    fn a_saved_message_written_over_is_told_by_itself() {
        let says: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(vec!["hi".into(); 12]));
        let (answers, theirs) = (vrchat(says.clone()), Arc::new(AtomicBool::new(false)));
        let other = theirs.clone();
        let (mut here, between, _, seen) = two(move |r| {
            if r.url.contains("/requestInvite/") {
                return Ok((403, b"{}".to_vec()));
            }
            let answer = answers(r)?;
            Ok((answer.0, if r.method == "PUT" && other.load(Ordering::SeqCst) { String::from_utf8(answer.1).unwrap().replace("words 2", "another's").into_bytes() } else { answer.1 }))
        });
        let list = || between.list.locked().values().cloned().collect::<Vec<_>>();
        assert!(pressed(|| here.request_invite_with(YOU, "words 1", None)).is_err());
        assert!(matches!(list()[..], [(true, Outcome::Done { status: 200, .. })]), "{:?}", list());
        theirs.store(true, Ordering::SeqCst);
        let sent = || seen.locked().iter().filter(|s| s.contains("/requestInvite/")).count();
        assert_eq!((pressed(|| here.request_invite_with(YOU, "words 2", None)).is_err(), sent(), list().len()), (true, 1, 2));
    }

    /// What the person changed over there while the picture came, and changed back: it was pressed before that, and does not go.
    #[test]
    fn a_press_does_not_outlive_a_stop_or_another_sign_in() {
        let (mut here, between, there, seen) = two(|_| json(serde_json::json!({})));
        let png = [&crate::vrchat_api::social::PNG_SIGNATURE[..], &[1; 40]].concat();
        let mut asks = || pressed(|| here.request_invite_with_photo(YOU, None, png.clone()));
        let (of_it, whose) = (Arc::downgrade(&between), there.clone());
        let stop_and_allow: Arc<dyn Fn() + Send + Sync> = Arc::new(move || drop(of_it.upgrade().unwrap().permission.fetch_add(2, Ordering::SeqCst)));
        let out_and_in: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let mut client = whose.locked();
            client.set_user(None);
            client.cookies = Cookies { auth: "kept-here".into(), ..Default::default() };
            client.set_user(Some(user()));
        });
        for change in [stop_and_allow.clone(), out_and_in.clone()] {
            *between.meanwhile.locked() = Some(Box::new(move || change()));
            assert!(asks().is_err());
            assert_eq!((seen.locked().len(), between.list.locked().len()), (0, 0));
        }
        *between.meanwhile.locked() = None;
        // The same while the press waits for a place there, before its first step.
        for change in [stop_and_allow, out_and_in] {
            between.busy.store(true, Ordering::SeqCst);
            let turned = between.turned_away.load(Ordering::SeqCst);
            std::thread::scope(|scope| {
                let pressing = scope.spawn(&mut asks);
                while between.turned_away.load(Ordering::SeqCst) == turned {
                    std::thread::sleep(Duration::from_millis(2));
                }
                change();
                between.busy.store(false, Ordering::SeqCst);
                assert!(pressing.join().unwrap().is_err());
            });
            assert_eq!(seen.locked().len(), 0);
        }
        assert_eq!((asks(), seen.locked().len()), (Ok(()), 1));
    }

    /// Started again as another device while the answer was lost: that one knows of nothing there, and "never" is not said. It
    /// is asked for by the one that pressed, for as long as this computer is that one.
    #[test]
    fn a_lost_answer_is_asked_for_by_the_device_that_pressed() {
        // (When it becomes another device: never; while VRChat has the press; while it asks what became of it.)
        for (when, lost, said, asked) in [("never", 2, Ok(()), 2), ("at VRChat", 1, Err(Error::OutcomeUnknown), 0), ("as it asks", 2, Err(Error::OutcomeUnknown), 1)] {
            let to: Arc<Mutex<Option<Arc<Between>>>> = Arc::default();
            let at_vrchat = to.clone();
            let (mut here, between, _, seen) = two(move |_| {
                if let Some(between) = at_vrchat.locked().as_ref() {
                    *between.device.locked() = "started again".into();
                }
                json(serde_json::json!({}))
            });
            *between.device.locked() = "pressed".into();
            *to.locked() = (when == "at VRChat").then(|| between.clone());
            between.renamed_as_it_asks.store(when == "as it asks", Ordering::SeqCst);
            between.lose.store(lost, Ordering::SeqCst);
            assert_eq!((pressed(|| here.boop(YOU, None)), seen.locked().len()), (said, 1), "{when}");
            assert_eq!(*between.recovers.locked(), vec!["pressed".to_string(); asked], "{when}");
        }
    }

    /// The hour's sweep, which writes to the disk, is a call of its own: letting an answer go never waits for the ledger.
    #[test]
    fn letting_go_of_answers_does_not_touch_the_ledger() {
        let desk = Desk::new(Ledger::open(None));
        *desk.swept.locked() = Instant::now().checked_sub(SWEEP_EVERY).unwrap_or_else(Instant::now);
        let ledger = desk.ledger.locked();
        let (theirs, (done, over)) = (desk.clone(), std::sync::mpsc::channel());
        std::thread::spawn(move || {
            theirs.let_go(|_| true);
            let _ = done.send(());
        });
        over.recv_timeout(Duration::from_secs(20)).expect("it waited for the ledger");
        drop(ledger);
        desk.sweep();
        assert!(desk.swept.locked().elapsed() < SWEEP_EVERY);
    }

    /// Whoever keeps the desk is replaced while an action of the old one is under way (the account's data opened anew): both
    /// write one list.
    #[test]
    fn an_older_desk_does_not_write_over_what_the_newer_did() {
        let file = std::env::temp_dir().join(format!("orbiters-desks-{}", std::process::id())).join("acts.bin");
        let hold = Arc::new(AtomicBool::new(true));
        let held = hold.clone();
        let (client, seen) = signed_in(move |_| {
            while held.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            json(serde_json::json!({}))
        });
        let lock = file.with_file_name("acts.lock");
        let old = Desk::of(file.clone(), lock.clone());
        let since = old.word("mac", now(&client));
        let boop = |id: &str| Want::Act { id: id.into(), since: since.clone(), deed: Deed::Boop { user: YOU.into(), emoji: None }, photo: None };
        let (first, second) = (id(&old, 1), id(&old, 2));
        assert_eq!(told(&old, "mac", ME, &client, boop(&first)).0, Said::Became { outcome: Outcome::Running });
        drop(old);
        let new = Desk::of(file.clone(), lock.clone());
        assert_eq!(told(&new, "mac", ME, &client, boop(&second)).0, Said::Became { outcome: Outcome::Running });
        assert_eq!(told(&new, "mac", ME, &client, boop(&id(&new, 3))).0, Said::Not { why: Why::Busy }, "and its limits are theirs together");
        hold.store(false, Ordering::SeqCst);
        while !new.places.locked().taken.is_empty() || seen.locked().len() < 2 {
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut kept = Ledger::open(Some(file.clone()));
        assert!([&first, &second].iter().all(|id| matches!(kept.ask("mac", id, 0), Outcome::Done { status: 200, .. })));
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    /// Asked with words of its own, past every page of this app: the group is looked at here, and the rules are this computer's.
    #[test]
    fn a_group_is_changed_by_the_rules_of_the_signed_in_computer() {
        use crate::groups::{RoleChange, RoleDraft};
        let (client, seen) = signed_in(vrchat(Arc::default()));
        let desk = Desk::new(Ledger::open(None));
        let s = |s: &str| s.to_string();
        let draft = |rights: &[&str]| RoleDraft { name: s("New"), permissions: rights.iter().map(|r| s(r)).collect(), self_assignable: true, ..Default::default() };
        let give = |group: &str, role: &str| Deed::MemberRole { group: s(group), user: s(YOU), role: s(role), add: true };
        let change = |change| Deed::ChangeRole { group: s("grp_a"), role: s("grol_mods"), change };
        let tries = [
            // It may, by the rules: a role of the group's below the account's own. (With the rest refused: the rules, and no fault.)
            (give("grp_b", "grol_a"), true),
            (Deed::NewRole { group: s("grp_a"), role: draft(&["group-members-viewall"]) }, true),
            (change(RoleChange { name: Some(s("Hosts")), ..Default::default() }), true),
            // What the account may not do there.
            (give("grp_b", "grol_top"), false),
            (Deed::NewPost { group: s("grp_b"), title: s("a"), text: s("b"), visibility: crate::groups::Visibility::Public, roles: vec![], notify: true }, false),
            // Nothing at all.
            (change(RoleChange::default()), false),
            // What gives power to people nobody chose.
            (Deed::NewRole { group: s("grp_a"), role: draft(&["group-bans-manage"]) }, false),
            // (One this app has no name for: VRChat's own list says what it is.)
            (Deed::NewRole { group: s("grp_a"), role: draft(&["group-something-new"]) }, false),
            (change(RoleChange { added_on_join: Some(true), ..Default::default() }), false),
            (change(RoleChange { requires_two_factor: Some(false), ..Default::default() }), false),
        ];
        for (deed, may) in tries {
            let before = seen.locked().iter().filter(|s| !s.starts_with("GET")).count();
            let what = format!("{deed:?}");
            let id = deed_id(desk.ledger.locked().next("mac").unwrap()).unwrap();
            let (said, _) = told(&desk, "mac", ME, &client, Want::Act { id, since: desk.word("mac", now(&client)), deed, photo: None });
            let sent = seen.locked().iter().filter(|s| !s.starts_with("GET")).count() - before;
            assert_eq!((sent, matches!(said, Said::Answer { .. })), (usize::from(may), may), "{what}: {said:?}");
        }
    }
}
