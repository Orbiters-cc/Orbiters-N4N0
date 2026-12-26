//! The signed-in computer's side: what another of the member's computers asks, made with this one's session and limits. A read
//! waits behind this computer's own; the same read asked twice is made once; an action is done once.

use super::carry::{frame, Message, Photo, Said, Want, Why, PART, VERSION};
use super::{Asked, Ledger, Outcome, Rule, Turn};
use crate::locks::*;
use crate::vrchat_api::{Client, ClientLock, Error, Form, Result, BASE};
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// A question is answered within this, if only with "under way" (the link gives one up after 20 s).
const ANSWER_IN: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 10_000 });
/// Requests under way for the other computers at most, all together.
const UNDER_WAY: usize = 8;
/// An answer too long for one reply is held this long for its parts.
const HELD_FOR: Duration = Duration::from_secs(90);
const HELD_MOST: usize = 16;
/// A picture sent with an action at most, as this app sends one itself.
pub const PHOTO_MOST: u64 = 10 * 1024 * 1024;

/// What the desk needs of whoever keeps it, for one question.
pub trait Room: Send + Sync {
    /// The asking computer may still be answered: one of this member's, sharing on. Asked before and after everything.
    fn still(&self) -> bool;
    /// The bytes of a picture that computer lends.
    fn fetch(&self, photo: &Photo) -> Option<Vec<u8>>;
    /// A picture this computer holds already.
    fn held_picture(&self, url: &str) -> Option<Vec<u8>>;
    /// The friends' list of the account `me` as this computer has it now; none while it has not read it.
    fn home(&self, me: &str) -> Option<Vec<u8>>;
    /// An action was done for it, or may have been.
    fn did(&self, rule: &'static Rule, outcome: &Outcome);
}

type Answer = std::result::Result<(u16, Arc<Vec<u8>>), Why>;

/// A read under way, and those who wait for it.
#[derive(Default)]
struct Read {
    answer: Mutex<Option<Answer>>,
    bell: Condvar,
}

struct Held {
    device: String,
    at: Instant,
    body: Arc<Vec<u8>>,
}

pub struct Desk {
    ledger: Mutex<Ledger>,
    reads: Mutex<HashMap<String, Arc<Read>>>,
    held: Mutex<HashMap<String, Held>>,
    acting: Mutex<usize>,
}

impl Desk {
    pub fn new(ledger: Ledger) -> Arc<Desk> {
        Arc::new(Desk { ledger: Mutex::new(ledger), reads: Mutex::default(), held: Mutex::default(), acting: Mutex::new(0) })
    }

    /// Everything of a computer that was removed.
    pub fn forget(&self, device: &str) {
        self.held.locked().retain(|_, h| h.device != device);
        self.ledger.locked().forget(device);
    }

    /// The reply to `message` of `device`. Waits (a few seconds at most): never on the link's own thread.
    pub fn answer(self: &Arc<Self>, device: &str, message: &[u8], client: &Arc<ClientLock>, room: &Arc<dyn Room>) -> Vec<u8> {
        let not = |why: Why| frame(&Said::Not { why }, &[]);
        // Its version first: the rest may be of words not known here.
        let version = serde_json::from_slice::<serde_json::Value>(message).ok().and_then(|m| m["v"].as_u64());
        if version != Some(VERSION as u64) {
            return frame(&Said::Version { v: VERSION }, &[]);
        }
        let Ok(Message { me, want, .. }) = serde_json::from_slice::<Message>(message) else { return not(Why::NotAllowed) };
        if !room.still() {
            return not(Why::Off);
        }
        let reply = match want {
            // An action's outcome is said whoever is signed in by now: it was done, or not.
            Want::Became { id } => frame(&Said::Became { outcome: self.ledger.locked().ask(device, &id, crate::diagnostics::now_ms() as i64) }, &[]),
            Want::More { token, from } => self.more(device, &token, from),
            Want::Home => match own(client, &me) {
                Err(why) => not(why),
                Ok(()) => match room.home(&me) {
                    Some(list) => self.said(device, 200, Arc::new(list)),
                    None => not(Why::Unavailable),
                },
            },
            Want::Picture { url } => match own(client, &me) {
                Err(why) => not(why),
                Ok(()) => match room.held_picture(&url) {
                    Some(bytes) => self.said(device, 200, Arc::new(bytes)),
                    None => {
                        let asked = url.clone();
                        self.read(device, format!("picture {url}"), client, &me, move |c| c.behind(|c| c.image(&asked)).map(|bytes| (200, bytes))) // i18n: not shown (a key)
                    }
                },
            },
            Want::Do { asked, photo, fresh } => match (own(client, &me), asked.rule(&me)) {
                (Err(why), _) => not(why),
                (_, Err(no)) => not(no.into()),
                (_, Ok(rule)) if !rule.changes() => {
                    let path = asked.path.clone();
                    // Never joined to one that may be answered from what is kept.
                    let key = if fresh { format!("fresh {}", asked.path) } else { asked.path }; // i18n: not shown (a key)
                    self.read(device, key, client, &me, move |c| c.behind(|c| c.read_for(rule, &path, fresh)))
                }
                (_, Ok(rule)) => self.act(device, rule, asked, photo, &me, client, room),
            },
        };
        // Removed or switched off while it was made: it is not given.
        if room.still() { reply } else { not(Why::Off) }
    }

    /// An answer as a reply, its rest held for its parts.
    fn said(&self, device: &str, status: u16, body: Arc<Vec<u8>>) -> Vec<u8> {
        let size = body.len() as u64;
        if body.len() <= PART {
            return frame(&Said::Answer { status, size, token: String::new() }, &body);
        }
        let Some(token) = super::carry::random_id() else { return frame(&Said::Not { why: Why::Unavailable }, &[]) };
        let reply = frame(&Said::Answer { status, size, token: token.clone() }, &body[..PART]);
        let mut held = self.held.locked();
        held.retain(|_, h| h.at.elapsed() < HELD_FOR);
        while held.len() >= HELD_MOST {
            let Some(oldest) = held.iter().min_by_key(|(_, h)| h.at).map(|(k, _)| k.clone()) else { break };
            held.remove(&oldest);
        }
        held.insert(token, Held { device: device.into(), at: Instant::now(), body });
        reply
    }

    fn more(&self, device: &str, token: &str, from: u64) -> Vec<u8> {
        let held = self.held.locked().get(token).filter(|h| h.device == device && h.at.elapsed() < HELD_FOR).map(|h| h.body.clone());
        let (Some(body), Ok(from)) = (held, usize::try_from(from)) else { return frame(&Said::Not { why: Why::Gone }, &[]) };
        if from >= body.len() {
            return frame(&Said::Not { why: Why::Gone }, &[]);
        }
        let to = body.len().min(from.saturating_add(PART));
        frame(&Said::Answer { status: 200, size: body.len() as u64, token: token.into() }, &body[from..to])
    }

    /// One read, by `key`: joined when it is under way for anybody, made on a thread of its own otherwise.
    fn read(self: &Arc<Self>, device: &str, key: String, client: &Arc<ClientLock>, me: &str, work: impl FnOnce(&mut Client) -> Result<(u16, Vec<u8>)> + Send + 'static) -> Vec<u8> {
        let key = format!("{me} {key}");
        let read = {
            let mut reads = self.reads.locked();
            match reads.get(&key) {
                Some(read) => read.clone(),
                None if reads.len() >= UNDER_WAY => return frame(&Said::Not { why: Why::Busy }, &[]),
                None => {
                    let read = Arc::new(Read::default());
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
                            Ok((status, body)) => Ok((status, Arc::new(super::without_private(&body)))),
                            Err(e) => Err(why(&e)),
                        });
                    });
                    if !started {
                        reads.remove(&key);
                        return frame(&Said::Not { why: Why::Unavailable }, &[]);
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
                return frame(&Said::Became { outcome: Outcome::Running }, &[]);
            }
            answer = read.bell.wait_timeout(answer, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        let answer = answer.clone();
        match answer {
            Some(Ok((status, body))) => self.said(device, status, body),
            Some(Err(why)) => frame(&Said::Not { why }, &[]),
            None => frame(&Said::Not { why: Why::Unavailable }, &[]),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn act(self: &Arc<Self>, device: &str, rule: &'static Rule, asked: Asked, photo: Option<Photo>, me: &str, client: &Arc<ClientLock>, room: &Arc<dyn Room>) -> Vec<u8> {
        let not = |why: Why| frame(&Said::Not { why }, &[]);
        // Its picture before it is written down as begun: without it nothing was.
        let png = match (rule.photo(), photo) {
            (false, None) => None,
            (true, Some(photo)) if photo.size <= PHOTO_MOST => match room.fetch(&photo).filter(|png| png.len() as u64 == photo.size && png.starts_with(crate::vrchat_api::social::PNG_SIGNATURE)) {
                Some(png) => Some(png),
                None => return not(Why::Photo),
            },
            _ => return not(Why::Photo),
        };
        {
            let mut acting = self.acting.locked();
            if *acting >= UNDER_WAY {
                return not(Why::Busy);
            }
            *acting += 1;
        }
        struct One(Arc<Desk>);
        impl Drop for One {
            fn drop(&mut self) {
                *self.0.acting.locked() -= 1;
            }
        }
        let one = One(self.clone());
        let turn = self.ledger.locked().begin(device, &asked, crate::diagnostics::now_ms() as i64);
        match turn {
            Turn::Refused => return not(Why::NotAllowed),
            Turn::Before(Outcome::Done { status, body }) => return self.said(device, status, Arc::new(body.into_bytes())),
            Turn::Before(outcome) => return frame(&Said::Became { outcome }, &[]),
            Turn::Go => {}
        }
        let (tx, rx) = std::sync::mpsc::sync_channel::<std::result::Result<(u16, Vec<u8>), Why>>(1);
        let (desk, from, id, me, client, room) = (self.clone(), device.to_string(), asked.id.clone(), me.to_string(), client.clone(), room.clone());
        let started = crate::threads::start("vrchat-through", move || {
            let _one = one;
            // Asked last, as it is about to go: taken back meanwhile, it is not done.
            let still = room.clone();
            let made = client.detached(
                "through_action",
                |c| signed(c, &me),
                |c| {
                    if !still.still() {
                        return Err(Error::Disabled);
                    }
                    c.act_for(rule, &asked, png)
                },
            );
            let (outcome, said) = match made {
                Ok((status, body)) => {
                    let body = super::without_private(&body);
                    desk.ledger.locked().finish(&from, &asked.id, Some((status, &body)));
                    (Outcome::Done { status, body: String::new() }, Some(Ok((status, body))))
                }
                // VRChat said no, or it was never sent: certain.
                Err(e) if certain(&e) => {
                    desk.ledger.locked().undone(&from, &asked.id);
                    (Outcome::Never, Some(Err(why(&e))))
                }
                Err(_) => {
                    desk.ledger.locked().finish(&from, &asked.id, None);
                    (Outcome::Unknown, None)
                }
            };
            if outcome != Outcome::Never {
                room.did(rule, &outcome);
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
            Ok(Ok((status, body))) => self.said(device, status, Arc::new(body)),
            Ok(Err(why)) => not(why),
            // Still under way, or nobody knows: the ledger says which.
            Err(_) => frame(&Said::Became { outcome: self.ledger.locked().ask(device, &id, crate::diagnostics::now_ms() as i64) }, &[]),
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
        Ok((r.status, r.body))
    }

    /// One action of the list for another computer, as this one would send it.
    fn act_for(&mut self, rule: &'static Rule, asked: &Asked, png: Option<Vec<u8>>) -> Result<(u16, Vec<u8>)> {
        self.authenticated()?;
        let (body, form) = match png {
            Some(bytes) => {
                let data = asked.body.clone().unwrap_or_else(|| "{}".into());
                (None, Some(Form { fields: vec![("data", data)], file_field: "image", file_name: "image.png", mime: "image/png", bytes }))
            }
            None => (asked.body.clone(), None),
        };
        let sent = self.request_with(rule.family, rule.method, format!("{BASE}{}", asked.path), None, body, form, &AS_IT_IS, None);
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
            assert_eq!(r.cookie, "auth=kept-here", "with this computer's own session");
            self.seen.locked().push(format!("{} {} {}", r.method, r.url.strip_prefix(BASE).unwrap_or(&r.url), r.body.clone().or(r.form.as_ref().map(|f| format!("{} + {}", f.fields[0].1, f.bytes.len()))).unwrap_or_default()).trim().to_string());
            (self.route)(&r).map(|(status, body)| Response { status, cookies: vec![], retry_after: (status == 429).then(|| "9".into()), location: None, body })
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
        lent: Mutex<Option<Vec<u8>>>,
        did: Mutex<Vec<(&'static str, Outcome)>>,
        crossed: Mutex<Vec<Vec<u8>>>,
    }
    struct There(Arc<Between>);
    impl Room for There {
        fn still(&self) -> bool {
            !self.0.off.load(Ordering::SeqCst)
        }
        fn fetch(&self, _: &Photo) -> Option<Vec<u8>> {
            self.0.lent.locked().clone()
        }
        fn held_picture(&self, _: &str) -> Option<Vec<u8>> {
            None
        }
        fn home(&self, me: &str) -> Option<Vec<u8>> {
            (me == ME).then(|| b"the list".to_vec())
        }
        fn did(&self, rule: &'static Rule, outcome: &Outcome) {
            self.0.did.locked().push((rule.method, outcome.clone()));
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
    fn the_friends_list_comes_without_a_request() {
        let (mut here, _, there, seen) = two(|_| panic!("nothing is asked of VRChat"));
        assert_eq!(here.home().unwrap(), b"the list");
        assert_eq!(there.locked().home().unwrap_err(), Error::NotThrough);
        assert!(seen.locked().is_empty());
    }

    #[test]
    fn a_long_answer_comes_in_parts_and_a_picture_too() {
        let long: Vec<u8> = (0..PART * 2 + 77).map(|i| (i % 251) as u8).collect();
        let whole = long.clone();
        let (mut here, between, _, seen) = two(move |_| Ok((200, whole.clone())));
        assert!(here.image("https://api.vrchat.cloud/api/1/image/file_a/1/256").unwrap() == long);
        assert_eq!((seen.locked().len(), between.crossed.locked().len()), (1, 6), "one request, three replies");
        assert_eq!(here.image("https://example.com/a.png").unwrap_err(), Error::UnsafeUrl);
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
        let asked = Asked { id: "0".repeat(32), method: "POST".into(), path: format!("/requestInvite/{YOU}/photo"), body: Some("{}".into()), pressed: true };
        let message = serde_json::to_vec(&Message { v: VERSION, me: ME.into(), want: Want::Do { asked, photo: Some(Photo { hash: "a".into(), size: 13 }), fresh: false } }).unwrap();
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
