//! The signed-in computer's side: what another of the member's computers asks, made with this one's session and limits. A read
//! waits behind this computer's own; the same read asked twice is made once; an action is done once.
//!
//! It trusts nothing it is told: a request goes by the list, a picture's address by its own look at it, the rest of an answer to
//! the device and the account it was for. Every answer leaves by [`Desk::leaves`], which gives none that carries a session.

use super::carry::{frame, Message, Photo, Said, Want, Why, PART, VERSION};
use super::wall::{carries_a_session, is_picture, Served};
use super::deed::Made;
use super::{Asked, Ledger, Outcome, Rule, Turn};
use crate::locks::*;
use crate::vrchat_api::{Client, ClientLock, Error, Form, Held as Leaving, Leave, Result, BASE};
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// A question is answered within this, if only with "under way" (the link gives one up after 20 s).
const ANSWER_IN: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 10_000 });
/// Requests under way for the other computers at most, all together.
const UNDER_WAY: usize = 8;
/// Of these, for one of them.
const OF_ONE: usize = 2;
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
    /// Whether nobody is signed in here as `me` for certain: not a sign-in on its way back, or being renewed.
    fn signed_out(&self, me: &str) -> bool;
    /// The bytes of a picture that computer lends.
    fn fetch(&self, photo: &Photo) -> Option<Vec<u8>>;
    /// A picture this computer holds already.
    fn held_picture(&self, me: &str, url: &str) -> Option<Vec<u8>>;
    /// The friends' list of the account `me` as this computer has it now; none while it has not read it.
    fn home(&self, me: &str) -> Option<Vec<u8>>;
    /// An action was done for it, or may have been.
    fn did(&self, made: &Made, outcome: &Outcome);
}

type Answer = std::result::Result<(u16, Arc<Vec<u8>>), Why>;

/// A read under way, and those who wait for it.
struct Read {
    /// Whom it was begun for.
    device: String,
    answer: Mutex<Option<Answer>>,
    bell: Condvar,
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

pub struct Desk {
    ledger: Mutex<Ledger>,
    reads: Mutex<HashMap<String, Arc<Read>>>,
    held: Mutex<HashMap<String, Held>>,
    /// Whom each action under way is done for.
    acting: Mutex<Vec<String>>,
}

impl Desk {
    pub fn new(ledger: Ledger) -> Arc<Desk> {
        Arc::new(Desk { ledger: Mutex::new(ledger), reads: Mutex::default(), held: Mutex::default(), acting: Mutex::default() })
    }

    /// Everything of a computer that was removed.
    pub fn forget(&self, device: &str) {
        self.let_go(|d| d != device);
        self.ledger.locked().forget(device);
    }

    /// The answers held for their parts go: every one past its time, and those of a computer that is not `served` any more.
    pub fn let_go(&self, served: impl Fn(&str) -> bool) {
        self.held.locked().retain(|_, h| h.at.elapsed() < HELD_FOR && served(&h.device));
    }

    /// The reply to `message` of `device`. Waits (a few seconds at most): never on the link's own thread.
    pub fn answer(self: &Arc<Self>, device: &str, message: &[u8], client: &Arc<ClientLock>, room: &Arc<dyn Room>) -> Vec<u8> {
        let before = client.locked_as("through_check").session_values();
        let (me, out) = self.reply(device, message, client, room);
        let now = client.locked_as("through_check").session_values();
        // Removed or switched off while it was made, or while the client was waited for: it is not given. Asked last.
        let out = match room.refuses() {
            // Its use ends with these words over there ([`Why::ends`]): not for a moment's gap here.
            None if matches!(&out, Out::Say(Said::Not { why: Why::SignedOut })) && !room.signed_out(&me) => not(Why::Unavailable),
            None => out,
            Some(why) => {
                self.let_go(|d| d != device);
                not(why)
            }
        };
        self.leaves(device, &me, out, &[&now[..], &before[..]])
    }

    /// The one way out to another computer: nothing passes that carries a session (`sessions`: this computer's own, as it is
    /// now and as it was when the question came), whatever was asked and wherever the answer is from.
    fn leaves(&self, device: &str, me: &str, out: Out, sessions: &[&[String]; 2]) -> Vec<u8> {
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
            return frame(&Said::Not { why: Why::NotAllowed }, &[]);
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

    /// The account a question is for, and what is said to it.
    fn reply(self: &Arc<Self>, device: &str, message: &[u8], client: &Arc<ClientLock>, room: &Arc<dyn Room>) -> (String, Out) {
        // Its version first: the rest may be of words not known here.
        let version = serde_json::from_slice::<serde_json::Value>(message).ok().and_then(|m| m["v"].as_u64());
        if version != Some(VERSION as u64) {
            return (String::new(), Out::Say(Said::Version { v: VERSION }));
        }
        let Ok(Message { me, want, .. }) = serde_json::from_slice::<Message>(message) else { return (String::new(), not(Why::NotAllowed)) };
        if let Some(why) = room.refuses() {
            return (me, not(why));
        }
        let out = match want {
            Want::Acts => Out::Answer(200, Arc::new(b"true".to_vec())),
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
            Want::Act { id, deed, photo } => match (own(client, &me), deed.made(&me, photo.is_some())) {
                (Err(why), _) => not(why),
                (_, None) => not(Why::NotAllowed),
                (_, Some(made)) => {
                    let digest = deed.digest(&me, photo.as_ref().map(|p| p.hash.as_str()));
                    self.act(device, id, digest, made, photo, &me, client, room)
                }
            },
        };
        (me, out)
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
                None if reads.len() >= UNDER_WAY || reads.values().filter(|r| r.device == device).count() >= OF_ONE => return not(Why::Busy),
                None => {
                    let read = Arc::new(Read { device: device.into(), answer: Mutex::default(), bell: Condvar::new() });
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

    #[allow(clippy::too_many_arguments)]
    fn act(self: &Arc<Self>, device: &str, id: String, digest: String, made: Made, photo: Option<Photo>, me: &str, client: &Arc<ClientLock>, room: &Arc<dyn Room>) -> Out {
        // Its picture before it is written down as begun: without it nothing was.
        let png = match photo {
            None => None,
            Some(photo) if photo.size <= PHOTO_MOST => match room.fetch(&photo).filter(|png| png.len() as u64 == photo.size && png.starts_with(crate::vrchat_api::social::PNG_SIGNATURE)) {
                Some(png) => Some(png),
                None => return not(Why::Photo),
            },
            _ => return not(Why::Photo),
        };
        {
            let mut acting = self.acting.locked();
            if acting.len() >= UNDER_WAY || acting.iter().filter(|d| *d == device).count() >= OF_ONE {
                return not(Why::Busy);
            }
            acting.push(device.into());
        }
        struct One(Arc<Desk>, String);
        impl Drop for One {
            fn drop(&mut self) {
                let mut acting = self.0.acting.locked();
                if let Some(at) = acting.iter().position(|d| *d == self.1) {
                    acting.swap_remove(at);
                }
            }
        }
        let one = One(self.clone(), device.into());
        let turn = self.ledger.locked().begin(device, &id, digest, crate::diagnostics::now_ms() as i64);
        match turn {
            Turn::Refused => return not(Why::NotAllowed),
            Turn::Before(Outcome::Done { status, body }) => return Out::Answer(status, Arc::new(body.into_bytes())),
            Turn::Before(outcome) => return Out::Say(Said::Became { outcome }),
            Turn::Go => {}
        }
        let (tx, rx) = std::sync::mpsc::sync_channel::<std::result::Result<(u16, Vec<u8>), Why>>(1);
        let (desk, from, asked, me, client, room) = (self.clone(), device.to_string(), id.clone(), me.to_string(), client.clone(), room.clone());
        let started = crate::threads::start("vrchat-through", move || {
            let _one = one;
            // Asked last, its turn come and nothing left to wait for: taken back meanwhile, it is not done.
            let (left, refused) = (std::cell::Cell::new(false), std::cell::Cell::new(None));
            let leave = || match room.refuses() {
                None => {
                    left.set(true);
                    Some(Box::new(()) as Box<dyn Leaving>)
                }
                why => {
                    refused.set(why);
                    None
                }
            };
            let sent = client.detached("through_action", |c| signed(c, &me), |c| c.behind(|c| c.act_for(&made, png, Box::new(leave))));
            let (outcome, said) = match sent {
                Ok((status, body)) => {
                    let body = super::without_private(&body, &me);
                    desk.ledger.locked().finish(&from, &asked, Some((status, &body)));
                    (Outcome::Done { status, body: String::new() }, Some(Ok((status, body))))
                }
                // VRChat said no, or it was never sent: certain.
                Err(e) if !left.get() || certain(&e) => {
                    desk.ledger.locked().undone(&from, &asked);
                    (Outcome::Never, Some(Err(refused.take().unwrap_or_else(|| why(&e)))))
                }
                Err(_) => {
                    desk.ledger.locked().finish(&from, &asked, None);
                    (Outcome::Unknown, None)
                }
            };
            // One VRChat refused changed nothing: it is not said to have been done.
            if !matches!(outcome, Outcome::Never | Outcome::Done { status: 400.., .. }) {
                room.did(&made, &outcome);
            }
            if let Some(said) = said {
                let _ = tx.try_send(said);
            }
        });
        if !started {
            self.ledger.locked().undone(device, &id);
            return not(Why::Unavailable);
        }
        match rx.recv_timeout(ANSWER_IN) {
            Ok(Ok((status, body))) => Out::Answer(status, Arc::new(body)),
            Ok(Err(why)) => not(why),
            // Still under way, or nobody knows: the ledger says which.
            Err(_) => Out::Say(Said::Became { outcome: self.ledger.locked().ask(device, &id, crate::diagnostics::now_ms() as i64) }),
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

/// Errors that say for certain that nothing was done.
fn certain(e: &Error) -> bool {
    matches!(e, Error::Disabled | Error::Unauthorized | Error::RateLimited(_) | Error::Refused(..) | Error::NotFound | Error::NotYours)
}

fn why(e: &Error) -> Why {
    match e {
        Error::RateLimited(wait) => Why::Wait(wait.as_secs().max(1)),
        Error::Refused(status, words) => Why::Refused(*status, words.clone()),
        Error::NotFound => Why::Refused(404, String::new()),
        Error::Unauthorized => Why::SignedOut,
        Error::Disabled => Why::Off,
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

    /// One action for another computer, as this one would send it, if `leave` lets it go once its turn has come.
    fn act_for(&mut self, made: &Made, png: Option<Vec<u8>>, leave: Leave) -> Result<(u16, Vec<u8>)> {
        self.authenticated()?;
        let (body, form) = match png {
            Some(bytes) => {
                let data = made.body.clone().unwrap_or_else(|| "{}".into());
                (None, Some(Form { fields: vec![("data", data)], file_field: "image", file_name: "image.png", mime: "image/png", bytes }))
            }
            None => (made.body.clone(), None),
        };
        let sent = self.request_with(made.family, made.method, format!("{BASE}{}", made.path), None, body, form, &AS_IT_IS, Some(leave));
        match sent {
            Ok(r) => Ok((r.status, r.body)),
            // A connection that broke, a 5xx: whatever kind it is of, it may have been done.
            // The grant ended or the session was over after it went: the same.
            Err(Error::OutcomeUnknown | Error::Unavailable | Error::InvalidResponse | Error::DeadlineExceeded | Error::Disabled | Error::Unauthorized) => {
                // It may have changed something: what was read before it answers nobody any more.
                self.caches.locked().raw.clear();
                Err(Error::OutcomeUnknown)
            }
            Err(e) => Err(e),
        }
    }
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
    use super::super::deed::Deed;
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
        lent: Mutex<Option<Vec<u8>>>,
        did: Mutex<Vec<(&'static str, Outcome)>>,
        crossed: Mutex<Vec<Vec<u8>>>,
    }
    struct There(Arc<Between>);
    impl Room for There {
        fn refuses(&self) -> Option<Why> {
            self.0.off.load(Ordering::SeqCst).then_some(Why::Off)
        }
        fn signed_out(&self, _: &str) -> bool {
            true
        }
        fn fetch(&self, _: &Photo) -> Option<Vec<u8>> {
            self.0.lent.locked().clone()
        }
        fn held_picture(&self, me: &str, url: &str) -> Option<Vec<u8>> {
            (me == ME && url.contains("file_kept")).then(|| b"\x89PNG\r\n\x1a\nkept".to_vec())
        }
        fn home(&self, me: &str) -> Option<Vec<u8>> {
            (me == ME).then(|| b"the list".to_vec())
        }
        fn did(&self, made: &Made, outcome: &Outcome) {
            self.0.did.locked().push((made.method, outcome.clone()));
        }
    }
    struct Link {
        desk: Arc<Desk>,
        client: Arc<ClientLock>,
        between: Arc<Between>,
    }
    impl Carrier for Link {
        fn carry(&self, message: &[u8], _: Duration) -> Carried {
            if self.between.cut.load(Ordering::SeqCst) {
                return Carried::NotSent;
            }
            if self.between.older.load(Ordering::SeqCst) {
                return Carried::Older;
            }
            if String::from_utf8_lossy(message).contains("more") && self.between.full.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok() {
                return Carried::Answer(frame(&Said::Not { why: Why::Busy }, &[]));
            }
            let room: Arc<dyn Room> = Arc::new(There(self.between.clone()));
            let reply = self.desk.answer("mac", message, &self.client, &room);
            self.between.crossed.locked().extend([message.to_vec(), reply.clone()]);
            if self.between.lose.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok() {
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
        let reply = desk.answer(device, &message, client, &(Arc::new(There(Arc::default())) as Arc<dyn Room>));
        let (said, bytes) = super::super::carry::unframe(&reply).unwrap();
        (said, bytes.to_vec())
    }

    fn get(path: &str) -> Want {
        Want::Do { asked: Asked::get(path), fresh: false }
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
        let boop = |id: char| serde_json::to_vec(&Message { v: VERSION, me: ME.into(), want: Want::Act { id: id.to_string().repeat(32), deed: Deed::Boop { user: YOU.into(), emoji: None }, photo: None } }).unwrap();
        limiter.locked().waiting.insert("invites", 1);
        desk.answer("mac", &boop('a'), &client, &room);
        between.off.store(true, Ordering::SeqCst);
        limiter.locked().waiting.insert("invites", 0);
        let done = |id: char| {
            let since = Instant::now();
            loop {
                let outcome = desk.ledger.locked().ask("mac", &id.to_string().repeat(32), 0);
                if outcome != Outcome::Running {
                    return outcome;
                }
                assert!(since.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        assert_eq!((done('a'), seen.locked().len()), (Outcome::Never, 0));
        between.off.store(false, Ordering::SeqCst);
        desk.answer("mac", &boop('b'), &client, &room);
        assert!(matches!(done('b'), Outcome::Done { status: 403, .. }));
        // The action's thread says what it did after the ledger has it, and gives its place back last.
        while !desk.acting.locked().is_empty() {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(between.did.locked().is_empty());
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
            fn did(&self, _: &Made, _: &Outcome) {}
        }
        let (client, _) = signed_in(|_| panic!("nothing is asked of VRChat"));
        let room: Arc<dyn Room> = Arc::new(Leaving(client.clone(), Arc::default()));
        let message = serde_json::to_vec(&Message { v: VERSION, me: ME.into(), want: Want::Home }).unwrap();
        let reply = Desk::new(Ledger::open(None)).answer("mac", &message, &client, &room);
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
        assert_eq!(between.did.locked().len(), 2);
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

    /// Every change this app's own client makes for a person has its name in [`Deed`]: one written another way stays behind.
    #[test]
    fn what_the_app_does_goes_through_as_the_app_does_it() {
        use crate::groups::{ArtSlot, PostDraft, RoleChange, RoleDraft, Visibility};
        use crate::launcher::{BannerChoice, ProfileEdit};
        use crate::vrchat_api::social::own_profile_body;
        use crate::vrchat_api::{CreateAccess, InstanceRegion, Leave, MessageKind};
        const WORLD: &str = "wrld_00000000-0000-4000-8000-000000000003";
        const AVATAR: &str = "avtr_00000000-0000-4000-8000-000000000004";
        const FILE: &str = "https://api.vrchat.cloud/api/1/file/file_a/1/file";
        let instance = format!("12345~private({YOU})~region(eu)~nonce(ab-1)");
        let place = format!("{WORLD}:{instance}");
        let (mut here, _, _, seen) = two(|_| json(serde_json::json!({})));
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
            assert_eq!(seen.locked().len(), sent, "{what}");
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
        goes("invite", &mut |c| drop(c.invite(YOU, &place, Some(3))));
        goes("request saying", &mut |c| drop(c.request_invite_saying(YOU, 3)));
        goes("answer", &mut |c| drop(c.answer_invite("not_a-1", 3)));
        goes("hide", &mut |c| drop(c.hide_notification("not_a-1")));
        for kind in [MessageKind::Invite, MessageKind::Request, MessageKind::Answer, MessageKind::RequestAnswer] {
            goes("saved message", &mut |c| drop(c.write_saved_message(kind, 2, "soon")));
        }
        for emoji in ["default_heart", "file_a-1@2", "inv_a-1"] {
            goes(emoji, &mut |c| drop(c.boop(YOU, Some(emoji))));
        }
        goes("join group", &mut |c| drop(c.join_group("grp_a")));
        goes("group art", &mut |c| drop(c.set_group_art("grp_a", ArtSlot::Banner, "file_a", go())));
        goes("give role", &mut |c| drop(c.set_member_role("grp_a", YOU, "grol_a", true, go())));
        goes("take role", &mut |c| drop(c.set_member_role("grp_a", YOU, "grol_a", false, go())));
        goes("new role", &mut |c| drop(c.create_role("grp_a", &role, go())));
        goes("change role", &mut |c| drop(c.update_role("grp_a", "grol_a", &RoleChange { name: Some("Hosts".into()), ..Default::default() }, go())));
        goes("delete role", &mut |c| drop(c.delete_role("grp_a", "grol_a", go())));
        goes("post", &mut |c| drop(c.create_post("grp_a", &post, go())));
        goes("delete post", &mut |c| drop(c.delete_post("grp_a", "not_a-1", go())));
    }

    #[test]
    fn a_picture_goes_with_an_invite_and_is_looked_at_again_there() {
        let (mut here, between, _, seen) = two(|_| json(serde_json::json!({})));
        let mut png = crate::vrchat_api::social::PNG_SIGNATURE.to_vec();
        png.extend([1; 40]);
        pressed(|| here.request_invite_with_photo(YOU, Some(2), png.clone())).unwrap();
        assert_eq!(*seen.locked(), [format!("POST /requestInvite/{YOU}/photo {{\"requestSlot\":2}} + 48")]);
        assert!(between.lent.locked().is_none(), "not lent any longer");
        let (client, _) = signed_in(|_| panic!("nothing is sent"));
        *between.lent.locked() = Some(b"not a picture".to_vec());
        let deed = Deed::RequestInvite { user: YOU.into(), slot: None };
        let message = serde_json::to_vec(&Message { v: VERSION, me: ME.into(), want: Want::Act { id: "0".repeat(32), deed, photo: Some(Photo { hash: "a".into(), size: 13 }) } }).unwrap();
        let room: Arc<dyn Room> = Arc::new(There(between.clone()));
        let reply = Desk::new(Ledger::open(None)).answer("mac", &message, &client, &room);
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
}
