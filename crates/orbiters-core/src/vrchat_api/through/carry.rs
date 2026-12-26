//! The asking computer's side: a client's requests handed to the signed-in computer instead of VRChat ([`Client::through`]).
//! Everything above it (pages, caches, parsing) is as with a session of its own.

use super::deed::Deed;
use super::{Asked, Outcome};
use crate::vrchat_api::{error_message, Client, Error, Gate, Request, Response, Result, Transport, User, BASE};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The version of the words below: another one is told so.
pub const VERSION: u8 = 1;
/// One reply carries at most this much of an answer; the rest is asked for in parts.
pub const PART: usize = 900 * 1024;
/// A whole answer at most (as VRChat's own are read).
const WHOLE_MOST: u64 = 16 * 1024 * 1024;
/// A read with no deadline of its own is waited for this long.
const READ_WAIT: Duration = Duration::from_secs(45);
/// An action whose answer is missing is asked about this long.
const ASK_ABOUT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 25 });
const AGAIN: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 400 });

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Message {
    pub v: u8,
    /// The VRChat account it is for: another one signed in there answers nothing.
    pub me: String,
    pub want: Want,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "w", rename_all = "snake_case")]
pub enum Want {
    /// Something read, of the list ([`super::ALLOWED`]).
    Do {
        asked: Asked,
        /// A read that decides a change about to be sent ([`afresh`]): VRChat is asked now, whatever it said a moment ago.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        fresh: bool,
    },
    /// Something a person pressed there: `id` is what it is asked about by when its answer was lost, and never done twice for
    /// ([`super::deed_id`], by the number [`Want::Acts`] gave). What is sent for it is made by the signed-in computer
    /// ([`Deed::made`]).
    Act {
        id: String,
        /// [`Next::since`] as it was given with that number.
        since: String,
        deed: Deed,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        photo: Option<Photo>,
    },
    /// Whether that computer does what is pressed here at all (one of batch 1239's first part reads only), and what the
    /// next one's id begins with ([`Next`]): asked before each.
    Acts,
    /// What became of an action whose answer was lost.
    Became { id: String },
    /// A picture VRChat serves, by its address.
    Picture { url: String },
    /// The rest of an answer longer than one reply.
    More { token: String, from: u64 },
    /// The friends' list as that computer has it now: no request to VRChat at all.
    Home,
}

/// The answer to [`Want::Acts`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Next {
    pub next: u64,
    /// The mark of its list of what was done ([`super::Ledger`]).
    pub mark: String,
    /// The sign-in and the permission there are now, in words of that computer's own: what is pressed goes for these alone,
    /// however long it is on its way.
    pub since: String,
}

/// A picture sent with an action: fetched by its hash from the asking computer, by the link's own way for files.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Photo {
    pub hash: String,
    pub size: u64,
}

/// The head of a reply; an answer's bytes follow it ([`frame`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "s", rename_all = "snake_case")]
pub enum Said {
    /// VRChat's answer, `size` bytes in all; `token` asks for what did not fit.
    Answer {
        status: u16,
        size: u64,
        #[serde(default)]
        token: String,
    },
    /// Of an action, or of a read still under way ([`Outcome::Running`]: asked again, it is not made twice).
    Became { outcome: Outcome },
    /// Certain: nothing was done, and nothing is under way. An action that may have been done is [`Said::Became`], whatever else
    /// is to be said.
    Not { why: Why },
    /// These words are of a version this computer does not know.
    Version { v: u8 },
}

/// Why nothing was done.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    NotAllowed,
    /// No sign-in there now, or another account's.
    SignedOut,
    /// Not shared with this computer (any more).
    Off,
    /// Too much at once: again in a moment.
    Busy,
    /// VRChat told it to wait, in seconds.
    Wait(u64),
    Unavailable,
    /// The picture did not come, or is not one that may be sent.
    Photo,
    Refused(u16, String),
    /// It could not be written down first ([`super::Turn::Unwritten`]).
    Unwritten,
    /// A list of what was done is there and cannot be read ([`super::Turn::Unread`]).
    Unread,
    /// As much as is done for one computer in a minute or a day ([`super::A_MINUTE`], [`super::A_DAY`]).
    Enough,
    /// No saved message says it, and none may change for so many minutes.
    Words(u32),
    /// What was asked for more of is not held any more.
    Gone,
}

impl Why {
    /// Whether it ends the use of that computer, and not this one question alone.
    pub fn ends(&self) -> bool {
        matches!(self, Why::SignedOut | Why::Off)
    }
}

/// A head and its bytes as one message.
pub fn frame(said: &Said, bytes: &[u8]) -> Vec<u8> {
    let head = serde_json::to_vec(said).unwrap_or_default();
    let mut out = Vec::with_capacity(4 + head.len() + bytes.len());
    out.extend_from_slice(&(head.len() as u32).to_be_bytes());
    out.extend_from_slice(&head);
    out.extend_from_slice(bytes);
    out
}

pub fn unframe(message: &[u8]) -> Option<(Said, &[u8])> {
    let (len, rest) = message.split_first_chunk::<4>()?;
    let len = u32::from_be_bytes(*len) as usize;
    let head = rest.get(..len)?;
    Some((serde_json::from_slice(head).ok()?, &rest[len..]))
}

/// How a message went.
pub enum Carried {
    Answer(Vec<u8>),
    /// Certain: not a byte of it left this computer.
    NotSent,
    /// It may have arrived.
    Lost,
    /// The other computer's N4N0 does not know such messages yet.
    Older,
}

/// What brings a message to the signed-in computer: the member's own sealed link, never a server.
pub trait Carrier: Send + Sync {
    /// `still` is asked as late as it can be, right before the first byte goes: not so any more, nothing goes
    /// ([`Carried::NotSent`]).
    fn carry(&self, message: &[u8], within: Duration, still: &dyn Fn() -> bool) -> Carried;
    /// Which of the member's devices this one is now: the other computer keeps what it did by that. None while it cannot be said.
    fn who(&self) -> Option<String>;
    /// Holds `png` ready to be fetched by that computer, until [`Carrier::done_with`].
    fn lend(&self, png: &[u8]) -> Option<Photo>;
    fn done_with(&self, photo: &Photo);
    /// That computer said it answers no more: it is signed out, or not shared with this one ([`Why::ends`]).
    fn over(&self, _why: &Why) {}
}

thread_local! {
    static PRESSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FRESH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` with that flag of this thread set, and as it was once `f` returns, a panic included.
fn flagged<T>(flag: &'static std::thread::LocalKey<std::cell::Cell<bool>>, f: impl FnOnce() -> T) -> T {
    struct Back(&'static std::thread::LocalKey<std::cell::Cell<bool>>, bool);
    impl Drop for Back {
        fn drop(&mut self) {
            self.0.set(self.1);
        }
    }
    let _back = Back(flag, flag.replace(true));
    f()
}

/// Runs `f` as what a person pressed just now: only inside it does an action go through another computer (a flow, a rule and a
/// background pass never do). For this thread, until `f` returns.
pub fn pressed<T>(f: impl FnOnce() -> T) -> T {
    flagged(&PRESSED, f)
}

/// Runs `f`, whose reads decide a change it is about to send: none is answered with what VRChat said some minutes ago.
pub fn afresh<T>(f: impl FnOnce() -> T) -> T {
    flagged(&FRESH, f)
}

/// Whether this thread is doing what a person pressed ([`pressed`]).
pub fn is_pressed() -> bool {
    PRESSED.get()
}

/// Runs `f` as [`pressed`] when `yes`: a press that goes on in another thread carries its [`is_pressed`] there.
pub fn pressed_if<T>(yes: bool, f: impl FnOnce() -> T) -> T {
    if yes { pressed(f) } else { f() }
}

pub(crate) fn random_id() -> Option<String> {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut bytes = [0u8; 16];
    SystemRandom::new().fill(&mut bytes).ok()?;
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

struct Through {
    carrier: Arc<dyn Carrier>,
    me: String,
}

impl Through {
    fn message(&self, want: Want) -> Result<Vec<u8>> {
        serde_json::to_vec(&Message { v: VERSION, me: self.me.clone(), want }).map_err(|_| Error::InvalidResponse)
    }

    /// [`Self::not`] of what the other computer said: its goodbye is heard, whatever was asked.
    fn told(&self, why: Why) -> Error {
        if why.ends() {
            self.carrier.over(&why);
        }
        Self::not(why)
    }

    fn not(why: Why) -> Error {
        match why {
            Why::NotAllowed => Error::NotThrough,
            Why::Wait(seconds) => Error::RateLimited(Duration::from_secs(seconds.clamp(1, 3600))),
            Why::Refused(status, words) => Error::Refused(status, words),
            Why::Photo => Error::Upload,
            Why::Unwritten => Error::NotWrittenThere,
            Why::Unread => Error::NotReadThere,
            Why::Enough => Error::EnoughThere,
            Why::Words(minutes) => Error::MessagesWait(minutes),
            // Never this computer's "session expired": it has none.
            Why::SignedOut | Why::Off | Why::Busy | Why::Unavailable | Why::Gone => Error::Unavailable,
        }
    }

    /// The whole answer: what came with the first reply, and the rest in parts.
    fn whole(&self, first: &[u8], size: u64, token: &str, until: Instant) -> Result<Vec<u8>> {
        if size > WHOLE_MOST || first.len() as u64 > size {
            return Err(Error::InvalidResponse);
        }
        let mut body = first.to_vec();
        let mut misses = 0;
        while (body.len() as u64) < size {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() || misses > 3 {
                return Err(Error::Unavailable);
            }
            let more = self.message(Want::More { token: token.into(), from: body.len() as u64 })?;
            match self.carrier.carry(&more, left, &|| true) {
                Carried::Answer(reply) => match unframe(&reply) {
                    Some((Said::Answer { size: same, .. }, part)) if same == size && !part.is_empty() && body.len() as u64 + part.len() as u64 <= size => {
                        body.extend_from_slice(part);
                        misses = 0;
                    }
                    // Full for a moment, there: the same part again.
                    Some((Said::Not { why: Why::Busy }, _)) => std::thread::sleep(AGAIN.min(until.saturating_duration_since(Instant::now()))),
                    Some((Said::Not { why }, _)) => return Err(self.told(why)),
                    _ => return Err(Error::Unavailable),
                },
                Carried::Older => return Err(Error::Unavailable),
                Carried::NotSent | Carried::Lost => {
                    misses += 1;
                    std::thread::sleep(AGAIN);
                }
            }
        }
        Ok(body)
    }

    fn response(status: u16, body: Vec<u8>) -> Response {
        Response { status, cookies: Vec::new(), retry_after: None, location: None, body }
    }

    /// Something that changes nothing: asked again while nothing came back, within its time.
    fn read(&self, want: Want, until: Instant) -> Result<Response> {
        let message = self.message(want)?;
        let mut misses = 0;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(if misses > 0 { Error::Unavailable } else { Error::DeadlineExceeded });
            }
            match self.carrier.carry(&message, left, &|| true) {
                Carried::Older => return Err(Error::OlderThere),
                Carried::NotSent | Carried::Lost => {
                    misses += 1;
                    if misses > 2 {
                        return Err(Error::Unavailable);
                    }
                }
                Carried::Answer(reply) => match unframe(&reply) {
                    Some((Said::Answer { status, size, token }, part)) => return Ok(Self::response(status, self.whole(part, size, &token, until)?)),
                    Some((Said::Became { outcome: Outcome::Running }, _)) | Some((Said::Not { why: Why::Busy }, _)) => {}
                    Some((Said::Not { why }, _)) => return Err(self.told(why)),
                    Some((Said::Version { .. }, _)) => return Err(Error::OlderThere),
                    Some((Said::Became { .. }, _)) | None => return Err(Error::InvalidResponse),
                },
            }
            std::thread::sleep(AGAIN.min(until.saturating_duration_since(Instant::now())));
        }
    }

    /// Something a person pressed. `still`: whether the sign-in and the press it was made for are the ones of now; asked before
    /// every time it is handed on.
    fn press(&self, deed: Deed, png: Option<&[u8]>, until: Instant, still: &dyn Fn() -> Result<()>) -> Result<Response> {
        // A person's press alone: a flow, a rule and a background pass are never one.
        if !PRESSED.get() {
            return Err(Error::NotThrough);
        }
        let whom = self.carrier.who();
        let next = self.read(Want::Acts, until)?;
        let Next { next, mark, since } = serde_json::from_slice(&next.body).map_err(|_| Error::OlderThere)?;
        let id = super::deed_id((next, &mark)).ok_or(Error::Unavailable)?;
        let photo = match png {
            Some(png) => Some(self.carrier.lend(png).ok_or(Error::Upload)?),
            None => None,
        };
        let done = self.act(Want::Act { id: id.clone(), since, deed, photo: photo.clone() }, id, whom, until, still);
        photo.iter().for_each(|p| self.carrier.done_with(p));
        done
    }

    /// [`Self::press`]: sent once, as the device `whom`. With no answer, or one that does not say, it is asked about by its id,
    /// never sent again.
    fn act(&self, act: Want, id: String, whom: Option<String>, until: Instant, still: &dyn Fn() -> Result<()>) -> Result<Response> {
        let message = self.message(act)?;
        let as_it_was = || self.carrier.who() == whom;
        let carried = loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::DeadlineExceeded);
            }
            // Signed out, another account, or taken back while it waited: it does not go any more. Asked again once there is a
            // way to that computer; what happens between that and its arrival there is not seen here (docs/devices-sync.md).
            still()?;
            let carried = self.carrier.carry(&message, left, &|| as_it_was() && still().is_ok());
            // Full there for a moment, and nothing was begun: the same again.
            if !matches!(&carried, Carried::Answer(reply) if matches!(unframe(reply), Some((Said::Not { why: Why::Busy }, _)))) {
                break carried;
            }
            std::thread::sleep(AGAIN.min(until.saturating_duration_since(Instant::now())));
        };
        match carried {
            Carried::NotSent => return Err(still().err().unwrap_or(Error::Unavailable)),
            Carried::Older => return Err(Error::OlderThere),
            Carried::Lost => {}
            Carried::Answer(reply) => match unframe(&reply) {
                // Done, whatever comes of the rest of its words.
                Some((Said::Answer { status, size, token }, part)) => {
                    return Ok(Self::response(status, self.whole(part, size, &token, until).unwrap_or_default()));
                }
                Some((Said::Not { why }, _)) => return Err(self.told(why)),
                Some((Said::Version { .. }, _)) => return Err(Error::OlderThere),
                // It says no more in this answer (it may be that it could not give it then): that is asked about too.
                Some((Said::Became { outcome: Outcome::Unknown }, _)) => {}
                Some((Said::Became { outcome }, _)) => {
                    if let Some(known) = Self::known(outcome) {
                        return known;
                    }
                }
                None => {}
            },
        }
        // Past its own time too: what became of it is worth more than being quick.
        let ask = self.message(Want::Became { id })?;
        let until = Instant::now() + ASK_ABOUT;
        loop {
            std::thread::sleep(AGAIN);
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::OutcomeUnknown);
            }
            // Another device by now (started again on this computer): that one knows nothing of it there, and would hear "never".
            if self.carrier.who().is_some_and(|now| Some(now) != whom) {
                return Err(Error::OutcomeUnknown);
            }
            if let Carried::Answer(reply) = self.carrier.carry(&ask, left, &as_it_was) {
                match unframe(&reply) {
                    Some((Said::Became { outcome }, _)) => {
                        if let Some(known) = Self::known(outcome) {
                            return known;
                        }
                    }
                    // It answers no more, not even this: nobody here will know.
                    Some((Said::Not { why }, _)) if why.ends() => {
                        self.told(why);
                        return Err(Error::OutcomeUnknown);
                    }
                    _ => {}
                }
            }
        }
    }

    fn known(outcome: Outcome) -> Option<Result<Response>> {
        Some(match outcome {
            Outcome::Running => return None,
            Outcome::Done { status, body } => Ok(Self::response(status, body.into_bytes())),
            Outcome::Unknown => Err(Error::OutcomeUnknown),
            Outcome::Never => Err(Error::Unavailable),
        })
    }
}

impl Transport for Through {
    fn through(&self) -> bool {
        true
    }

    fn home(&self) -> Result<Vec<u8>> {
        Ok(self.read(Want::Home, Instant::now() + READ_WAIT)?.body)
    }

    fn acts(&self) -> Result<bool> {
        match self.read(Want::Acts, Instant::now() + READ_WAIT) {
            Ok(_) => Ok(true),
            Err(Error::NotThrough) => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn send(&self, r: Request) -> Result<Response> {
        self.send_while(r, &|| Ok(()))
    }

    fn does(&self, deed: Deed, png: Option<Vec<u8>>, deadline: Option<Instant>, still: &dyn Fn() -> Result<()>) -> Result<Response> {
        self.press(deed, png.as_deref(), deadline.unwrap_or_else(|| Instant::now() + READ_WAIT), still)
    }

    fn send_while(&self, r: Request, still: &dyn Fn() -> Result<()>) -> Result<Response> {
        // Nothing of a sign-in, and no bytes for a storage address.
        if r.basic.is_some() || r.upload.is_some() {
            return Err(Error::NotThrough);
        }
        let until = r.deadline.unwrap_or_else(|| Instant::now() + READ_WAIT);
        if let Some(picture) = (r.method == "GET").then(|| super::wall::Served::of(&r.url)).flatten() {
            return self.read(Want::Picture { url: picture.url }, until);
        }
        let path = r.url.strip_prefix(BASE).ok_or(Error::NotThrough)?.to_string();
        if r.method == "GET" {
            let asked = Asked::get(path);
            asked.rule(&self.me).ok_or(Error::NotThrough)?;
            return self.read(Want::Do { asked, fresh: FRESH.get() }, until);
        }
        let (body, png) = match r.form {
            Some(form) => (form.fields.iter().find(|(name, _)| *name == "data").map(|(_, data)| data.clone()), Some(form.bytes)),
            None => (r.body, None),
        };
        let (deed, _) = Deed::of(r.method, &path, body.as_deref(), &self.me).filter(|(_, photo)| *photo == png.is_some()).ok_or(Error::NotThrough)?;
        let handoff = r.handoff;
        self.press(deed, png.as_deref(), until, &|| {
            still()?;
            if handoff.as_ref().is_some_and(|h| h.now().is_err()) { Err(Error::Disabled) } else { Ok(()) }
        })
    }
}

impl Client {
    /// A client with no session, whose requests another of the member's computers makes with its own: `user` is who that one is
    /// signed in as. Nothing is read from or written to this computer's session file.
    pub fn through(allowed: Arc<Gate>, user: User, carrier: Arc<dyn Carrier>) -> Client {
        let mut client = Client::new(allowed);
        client.store = None;
        client.origin = "through";
        // Paced where the requests are made; a wait VRChat asked of this computer is not that one's.
        client.limiter = Arc::new(std::sync::Mutex::new(crate::vrchat_api::Limiter { unpaced: true, ..Default::default() }));
        client.transport = Arc::new(Through { carrier, me: user.id.clone() });
        client.set_user(Some(user));
        client
    }

    /// The friends' list as the signed-in computer has it now, in the words of whoever keeps its desk ([`super::desk::Room::home`]).
    pub fn home(&mut self) -> Result<Vec<u8>> {
        self.authenticated()?;
        self.transport.home()
    }

    /// What is no single request here: said to the signed-in computer as what it is, which makes the requests of it.
    pub(in crate::vrchat_api) fn does(&mut self, deed: Deed, png: Option<Vec<u8>>) -> Result<()> {
        self.authenticated()?;
        let deadline = self.operation.map(|o| o.deadline);
        let r = self.transport.does(deed, png, deadline, &|| self.permitted())?;
        self.permitted().map_err(|_| Error::OutcomeUnknown)?;
        match r.status {
            200..=299 => Ok(()),
            403 | 404 => Err(Error::NotFound),
            status => Err(Error::Refused(status, error_message(&r.body))),
        }
    }

    /// Whether the signed-in computer does what is pressed here, and does not only read for this one.
    pub fn acts_there(&mut self) -> Result<bool> {
        self.authenticated()?;
        self.transport.acts()
    }

    /// Whether another computer makes this client's requests ([`Client::through`]).
    pub fn goes_through(&self) -> bool {
        self.transport.through()
    }
}
