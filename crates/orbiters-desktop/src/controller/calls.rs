//! N4N0 calls in the tray service (contracts `Docs/n4n0-calls.md`): presence and the friends this computer's VRCX and
//! VRCNext know (as hashes) go to Orbiters every minute while calls are on; the server's event stream brings incoming
//! calls and the other side's answer and candidates; the `orbiters-call` worker carries the audio peer to peer
//! (protocol `orbiters_core::call`). N4N0's panel lists the contacts while its Call menu is open and says who is
//! calling.
//!
//! Each call has a number of this side's own, which the worker's commands and events carry, and the server's events
//! are checked against the call's id: nothing a call that ended (or the worker that carried it) says acts on the next
//! one. The rules are [`CallsRuntime`]'s: its methods change the state and return what to do ([`Acts`]), which
//! [`Controller::calls_act`](super::Controller) does: the worker's commands, the requests to Orbiters (sent in order
//! by one thread, candidates batched) and what the panel says.
//!
//! This computer's addresses reach no one who only lets a call ring: the worker leaves the candidates out of the
//! descriptions, and each side's own wait until both took the call. Calls go through the relay only unless direct
//! calls are on (`N4n0Settings::direct_calls`), so the other side does not learn them then either.

use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use super::notify_sounds::Quiet;
use super::rest::{sooner, until, Part};
use super::{NoticeKind, Shared};
use crate::state::{CallContact, CallLink, CallPhase, CallView};
use orbiters_core::account::{Api, ApiError};
use orbiters_core::call::{self, AgainCommand, AgainEvent, CallCommand, CallEvent, EndReason, IceCandidate, IceServer};
use orbiters_core::vrchat_accounts::{self, LocalVrchat};
use orbiters_core::settings::N4n0Settings;
use orbiters_i18n::{fill, tr, tr_latin};
use orbiters_sound::{Ring, Ringing};
use serde_json::{json, Value};
use std::io::Write;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{mpsc, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Its failures said only when they last (batch 1209).
static CALLS_EVENTS: super::streak::Quiet = super::streak::Quiet::new("calls events"); // i18n: not shown (the log)
/// Its failures said only when they last (batch 1209).
static CALLS_PRESENCE: super::streak::Quiet = super::streak::Quiet::new("calls presence"); // i18n: not shown (the log)
/// The reads of the call contacts, failing for a while ([`super::streak::Quiet::warns`]).
static CALLS_CONTACTS: super::streak::Quiet = super::streak::Quiet::new("calls contacts"); // i18n: not shown (the log)

const PRESENCE_EVERY: Duration = Duration::from_secs(60);
const CONTACTS_EVERY: Duration = Duration::from_secs(30);
/// VRCX and VRCNext are read again after this.
const FRIENDS_EVERY: Duration = Duration::from_secs(5 * 60);
/// The most friends a presence report carries (the contract's limit).
const FRIENDS_MOST: usize = 5000;
/// Contacts shown on the panel at once.
pub const PAGE: usize = 4;
/// How long each phase may last before the call is given up: our call ringing at the friend's (Orbiters rings it
/// 30 s), a friend's ringing here, connecting once answered.
const CALLING_FOR: Duration = Duration::from_secs(40);
const RINGING_FOR: Duration = Duration::from_secs(35);
const CONNECTING_FOR: Duration = Duration::from_secs(30);
/// Candidates kept for a call while they cannot go yet.
const KEPT_MOST: usize = 64;
/// The event stream is opened again when nothing came for this long (Orbiters pings every 20 s): a connection that
/// died without a word (the computer slept, another network) would never ring again otherwise.
const STREAM_IDLE: Duration = Duration::from_secs(60);
/// A stream that failed is opened again after this, doubling up to [`STREAM_RETRY_MOST`].
const STREAM_RETRY: Duration = Duration::from_secs(2);
const STREAM_RETRY_MOST: Duration = Duration::from_secs(60);
/// The longest line of the event stream (a description is a few kB).
const EVENT_MOST: usize = 256 * 1024;
/// A new connection offered for a call under way is given this long before another is.
const AGAIN_AFTER: Duration = Duration::from_secs(4);
/// This side's candidates that come within this of each other go in one request.
const BATCH: Duration = Duration::from_millis(100);
/// Requests about a call give up after this; the relay servers' too (a caller waits on them).
const SIGNAL_TIMEOUT: Duration = Duration::from_secs(15);
const ICE_TIMEOUT: Duration = Duration::from_secs(10);

struct Worker {
    child: Child,
    stdin: ChildStdin,
    /// Which worker this is: the end of an earlier one's output says nothing about the calls of this one.
    number: u64,
    /// Ended by its own handle (`end_now`): its drop only waits for the process, never writes to it.
    ended: bool,
}

impl Worker {
    fn spawn(ctl: Shared, number: u64) -> anyhow::Result<Self> {
        let path = crate::worker::sibling_exe("orbiters-call");
        anyhow::ensure!(path.is_file(), "{}", tr!("The call worker was not found at {path}", path = path.display()));
        let mut cmd = Command::new(&path);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(crate::children::CONSOLE_WORKER);
        }
        let mut child = crate::children::start(&mut cmd, "call worker", crate::children::Tie::Job)?; // i18n: not shown (a process's role, in the log)
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");
        std::thread::Builder::new().name("call-stdout".into()).spawn(move || {
            for line in crate::worker::records(stdout, "call") {
                match serde_json::from_str::<CallEvent>(&line) {
                    Ok(e) => ctl.on_call_worker(e),
                    // Not the line: it may hold a description (addresses).
                    Err(e) => log_warn!("call: unexpected output ({} bytes): {e}", line.len(), e = e),
                }
            }
            ctl.on_call_worker_exit(number);
        })?;
        std::thread::Builder::new().name("call-stderr".into()).spawn(move || {
            crate::worker::log_lines(stderr).for_each(|line| log_info!("call: {}", line.strip_prefix("call: ").unwrap_or(&line)));
        })?;
        Ok(Self { child, stdin, number, ended: false })
    }

    fn send(&mut self, command: &CallCommand) -> std::io::Result<()> {
        writeln!(self.stdin, "{}", command.to_line())?;
        self.stdin.flush()
    }
}

impl Worker {
    /// Ends the worker at once, by its own process handle, without writing to it (a write to a worker that stopped
    /// reading could block): its media stops now. The process is waited for on a thread of its own.
    fn end_now(mut self) {
        let _ = self.child.kill();
        self.ended = true;
        std::thread::Builder::new().name("call-worker-end".into()).spawn(move || drop(self)).or_log("a thread could not be started");
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if self.ended {
            let _ = self.child.wait();
            return;
        }
        let _ = self.send(&CallCommand::Quit);
        for _ in 0..20 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
    }
}

/// The call under way.
#[derive(Debug)]
struct Call {
    /// This side's number for it: the worker's commands and events carry it.
    number: u64,
    /// The server's id, once it gave one (a caller's offer goes before).
    id: Option<String>,
    contact: String,
    name: String,
    phase: CallPhase,
    incoming: bool,
    /// When the phase began (its deadline counts from there).
    since: Instant,
    /// An incoming call's offer and relay servers, until it is answered.
    offer: Option<(String, Vec<IceServer>)>,
    /// The worker that took the call's offer or answer command: mute goes to it from then on, and its end ends the
    /// call.
    worker: Option<u64>,
    /// Both sides took the call: this side's candidates go to the other one as they come. Until then they wait in
    /// `outbox` (a caller's until the friend answered, a callee's until it answered itself).
    open: bool,
    outbox: Vec<IceCandidate>,
    /// The caller's candidates that came while the call rang here, for the worker once it is answered.
    inbox: Vec<IceCandidate>,
    connected_at: Option<u64>,
    muted: bool,
    levels: (f32, f32),
    /// How often the call was connected again (contracts, "A change of network"): the connection under way or made last.
    round: u32,
    /// It needs another connection, and has not got it yet.
    lost: bool,
    /// When this side last set about offering one.
    offered_at: Option<Instant>,
    /// The ring its phase asks for ([`Call::rings`]), as last looked at, and its sound: in the call itself, so whatever
    /// ends the call ends it too.
    ring: Option<Ring>,
    ringing: Option<Ringing>,
}

impl Call {
    fn new(number: u64, contact: String, name: String, incoming: bool, now: Instant) -> Self {
        Self {
            number,
            id: None,
            contact,
            name,
            phase: if incoming { CallPhase::Ringing } else { CallPhase::Calling },
            incoming,
            since: now,
            offer: None,
            worker: None,
            open: false,
            outbox: Vec::new(),
            inbox: Vec::new(),
            connected_at: None,
            muted: false,
            levels: (0.0, 0.0),
            round: 0,
            lost: false,
            offered_at: None,
            ring: None,
            ringing: None,
        }
    }

    /// What rings on this computer now: our call until it is answered, or a friend's.
    fn rings(&self) -> Option<Ring> {
        match self.phase {
            CallPhase::Calling if !self.incoming => Some(Ring::Calling),
            CallPhase::Ringing if self.incoming => Some(Ring::Called),
            _ => None,
        }
    }

    /// This side, the caller, offers another connection now (its relay servers come next), unless it just did.
    fn offers_again(&mut self, now: Instant) -> Option<u64> {
        if self.incoming || self.phase != CallPhase::Connected || self.offered_at.is_some_and(|t| now.saturating_duration_since(t) < AGAIN_AFTER) {
            return None;
        }
        self.offered_at = Some(now);
        Some(self.number)
    }

    fn ringing_in(&self) -> bool {
        self.incoming && self.phase == CallPhase::Ringing
    }
}

/// How a call ended, for the panel (which everyone around reads).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ending {
    /// The friend declined our call.
    Declined,
    /// We declined theirs.
    DeclinedHere,
    /// Our call rang out.
    Unanswered,
    /// Theirs rang out, or they gave up before it was answered.
    Missed,
    Ended,
    /// The friend is in another call.
    Busy,
    Failed,
    /// Nothing got through this network.
    Unreachable,
}

impl Ending {
    fn text(self, name: &str, connected: bool) -> String {
        match self {
            Ending::Declined => fill(tr_latin("{name} can't talk right now."), &[("name", &name)]),
            Ending::DeclinedHere => fill(tr_latin("Call from {name} declined."), &[("name", &name)]),
            Ending::Unanswered => fill(tr_latin("{name} didn't answer."), &[("name", &name)]),
            Ending::Missed => fill(tr_latin("Missed call from {name}."), &[("name", &name)]),
            Ending::Ended => fill(tr_latin("Call with {name} ended."), &[("name", &name)]),
            Ending::Busy => fill(tr_latin("{name} is on another call."), &[("name", &name)]),
            Ending::Failed if connected => fill(tr_latin("The call with {name} dropped."), &[("name", &name)]),
            Ending::Failed => fill(tr_latin("The call with {name} could not connect."), &[("name", &name)]),
            Ending::Unreachable => fill(tr_latin("The call with {name} could not connect: this network seems to block calls."), &[("name", &name)]),
        }
    }
}

/// Who a request about calls is made for: the API's address and the credential, as `CallsRuntime::identity` holds them.
/// Stamped on a request, a queued signal or a stream when it is made; what comes back, or is sent later, for another
/// stamp than the identity signed in then is dropped (an account switched meanwhile).
type Stamp = (String, String);

/// What asking for the relay servers gave.
#[derive(Debug)]
enum Relays {
    Got(Vec<IceServer>),
    /// Orbiters refused: the account has not N4N0 calls (`not_enabled`). Final: nothing of the call goes on.
    Denied,
    Failed(String),
}

impl super::Controller {
    /// This side's relay servers, with the credential of the identity signed in; a `not_enabled` refusal closes calls
    /// for that credential.
    fn relays(self: &Shared) -> Relays {
        let Some((api, token)) = self.calls_api() else { return Relays::Failed(tr("sign in to Orbiters to call.").to_string()) };
        match ice_servers(&api, &token) {
            Ok(servers) => Relays::Got(servers),
            Err(e) if super::calls_access::not_enabled(&e) => {
                self.calls_access_denied(&token);
                Relays::Denied
            }
            Err(e) => Relays::Failed(tr!("the call relay could not be reached: {error}", error = e)),
        }
    }

    /// Whether calls are still open to `whose`, the identity a press was made with.
    fn calls_still_open_to(self: &Shared, whose: &Option<super::calls_access::Whose>) -> bool {
        whose.is_some() && self.calls_identity().map(|(w, ..)| w) == *whose && self.calls_open()
    }
}

/// A request to Orbiters about a call, sent in order by one thread.
#[derive(Debug, PartialEq)]
enum Signal {
    /// `POST /n4n0/calls`: our offer; the answer gives the call its id.
    Create { number: u64, contact: String, offer: String },
    /// `POST /n4n0/calls/:id/answer`: the call is over when it fails.
    Answer { number: u64, id: String, sdp: String },
    /// `POST /n4n0/calls/:id/candidates`, with those that follow within [`BATCH`].
    /// `round`: the connection they are for.
    Candidates { id: String, round: u32, candidates: Vec<IceCandidate> },
    /// `POST /n4n0/calls/:id/again`: a step of connecting the call again. The worker asks again while it did not come to
    /// anything, so a failure is only logged.
    Again { id: String, body: Value },
    /// `POST /n4n0/calls/:id/decline` or `/end` (the call is over here: a failure is only logged).
    Close { id: String, decline: bool },
}

/// How loud `ring` plays (`None`: it does not). A friend's call stays silent when notifications do (`quiet`); our own is
/// the answer to the person's press, and rings whatever they told the others.
fn ring_volume(ring: Ring, settings: &N4n0Settings, quiet: Quiet) -> Option<f32> {
    let held = ring == Ring::Called && (quiet.windows || quiet.vrchat_busy);
    (settings.call_ring && settings.call_ring_volume > 0.0 && !held).then_some(settings.call_ring_volume.min(1.0))
}

/// What a change of the calls asks for.
#[derive(Debug, Default)]
struct Acts {
    /// The worker's commands, in order.
    worker: Vec<CallCommand>,
    /// Requests to Orbiters, in order.
    signals: Vec<Signal>,
    /// This call of ours is offered another connection, once its relay servers came.
    again: Option<u64>,
    /// What the panel says.
    say: Option<String>,
    notice: Option<(NoticeKind, String)>,
    /// What the window and the overlay show changed.
    publish: bool,
}

#[derive(Default)]
pub struct CallsRuntime {
    local: LocalVrchat,
    local_read: Option<Instant>,
    /// The friends' hashes for presence (made again only when VRCX and VRCNext are read again), and their digest.
    friend_hashes: Vec<String>,
    friends_digest: u64,
    /// The digest of the friend hashes Orbiters has (sent again when they change or the server lost them).
    friends_sent: Option<u64>,
    link: CallLink,
    contacts: Vec<CallContact>,
    contacts_read: Option<Instant>,
    /// Orbiters said who can be called, for this identity and link (`contacts` is its answer, not a list not read yet).
    contacts_known: bool,
    presence_sent: Option<Instant>,
    presence_retry_at: Option<Instant>,
    available_sent: Option<bool>,
    call: Option<Call>,
    /// The last number given to a call.
    numbered: u64,
    worker: Option<Worker>,
    /// The last number given to a worker.
    workers: u64,
    /// The thread that sends the requests about calls.
    signals: Option<mpsc::Sender<(Stamp, Signal)>>,
    /// One client for Orbiters while the server stays the same: its connections are kept between requests.
    client: Option<Api>,
    /// Direct calls are allowed (the N4N0 setting, read before each offer and answer). Off, calls go through the relay
    /// only: the other side sees the relay's address, never this computer's.
    direct: bool,
    /// The panel lists the contacts (N4N0's Call menu is open), and which one is chosen.
    pub(super) menu_open: bool,
    pub(super) picked: usize,
    /// The event stream open (or opening): its number and the credential it was opened with. A stream whose number
    /// is not this one any more ends at its next line (calls turned off, signed out, another account).
    streaming: Option<(u64, String)>,
    streams: u64,
    stream_failures: u32,
    stream_retry_at: Option<Instant>,
    stop: bool,
    /// The server (its API address) and the credential the state above is for: when either changes (an environment
    /// switch, another account), nothing of the other's is listed or callable any more.
    identity: Option<(String, String)>,
    /// Whether this Orbiters account has N4N0 calls (`controller/calls_access.rs`).
    pub(super) access: super::calls_access::CallsAccess,
    /// The toasts calls posted (a friend's name calling, a call's failure), most recent last: taken back when the account
    /// leaves.
    notices_shown: Vec<String>,
    /// Tests: the credential installed when the calls last left an account (`None` inside: nobody was).
    #[cfg(test)]
    pub(super) left_with: Option<Option<String>>,
}

// One minute allows twelve changes per member, including withdrawal. Leave room for
// two clients, each publishing the most recent state at most five times.
const PRESENCE_CHANGE: Duration = Duration::from_secs(12);

fn retry_delay(status: u16, header: Option<&str>) -> Duration {
    if status != 429 {
        return PRESENCE_EVERY;
    }
    header.and_then(|s| s.parse::<u64>().ok()).map(Duration::from_secs)
        .unwrap_or(PRESENCE_EVERY).max(PRESENCE_CHANGE)
}

impl CallsRuntime {
    fn presence_wait(&self, now: Instant, available: bool) -> Duration {
        let changed = self.available_sent != Some(available) || self.friends_sent != Some(self.friends_digest);
        let interval = if changed { PRESENCE_CHANGE } else { PRESENCE_EVERY };
        let next = self.presence_sent.map_or(Duration::ZERO, |t| interval.saturating_sub(now.saturating_duration_since(t)));
        next.max(self.presence_retry_at.map_or(Duration::ZERO, |at| at.saturating_duration_since(now)))
    }

    fn presence_failed(&mut self, now: Instant, delay: Duration) {
        self.presence_retry_at = now.checked_add(delay).or_else(|| now.checked_add(PRESENCE_EVERY));
    }

    /// Its calls numbered from `numbered` on.
    pub(super) fn from(numbered: u64) -> Self {
        Self { numbered, ..Self::default() }
    }

    fn current(&mut self, number: u64) -> Option<&mut Call> {
        self.call.as_mut().filter(|c| c.number == number)
    }

    /// Our call to `contact` starts (its relay servers come next): its number. None while another call is on.
    fn dial(&mut self, contact: &str, name: &str, now: Instant) -> Option<u64> {
        if self.call.is_some() {
            return None;
        }
        self.numbered += 1;
        self.call = Some(Call::new(self.numbered, contact.to_string(), name.to_string(), false, now));
        Some(self.numbered)
    }

    /// The worker's command that starts our call `number`, now that its relay servers came (none when it ended
    /// meanwhile).
    fn offer(&mut self, number: u64, ice_servers: Vec<IceServer>, mic: Option<String>) -> Option<CallCommand> {
        let c = self.current(number).filter(|c| !c.incoming && c.phase == CallPhase::Calling && c.worker.is_none())?;
        Some(CallCommand::Offer { call: number, ice_servers, mic, muted: c.muted, relay_only: !self.direct })
    }

    /// Our call `number` once its relay servers were asked for (`open`: calls are still open to the identity it was
    /// dialled with; `signed_in`: a direct call can still be signalled). Refused (`not_enabled`) or closed meanwhile, it
    /// ends: no worker starts, even for a direct call. Without relays, only a direct call goes on (without servers).
    fn dial_with_relays(&mut self, number: u64, relays: Relays, open: bool, signed_in: bool, mic: Option<String>) -> Acts {
        let fail = |rt: &mut Self, notice: Option<(NoticeKind, String)>| {
            let mut acts = if rt.current(number).is_some() { rt.finish(Ending::Failed, true) } else { Acts::default() };
            acts.notice = notice;
            acts
        };
        match relays {
            Relays::Denied => fail(self, Some((NoticeKind::Info, tr(super::calls_access::CALLS_SOON_TOLD).to_string()))),
            _ if !open => fail(self, None),
            Relays::Got(servers) => Acts { worker: self.offer(number, servers, mic).into_iter().collect(), ..Default::default() },
            Relays::Failed(e) if self.direct && signed_in => {
                log_warn!("calls ice-servers: {e}", e = e);
                Acts { worker: self.offer(number, Vec::new(), mic).into_iter().collect(), ..Default::default() }
            }
            Relays::Failed(e) => fail(self, Some((NoticeKind::Warning, tr!("Call: {message}", message = e)))),
        }
    }

    /// The press on Answer for ringing call `number`, once this side's relay servers were asked for. Only that call, still
    /// ringing, is answered, and only while calls are still open to the identity it was pressed with (`open`); a refusal
    /// declines it. Without relays it is answered as it came.
    fn answer_with_relays(&mut self, number: u64, relays: Relays, open: bool, mic: Option<String>, now: Instant) -> Acts {
        if self.call.as_ref().filter(|c| c.ringing_in()).map(|c| c.number) != Some(number) {
            return Acts::default();
        }
        match relays {
            Relays::Denied => return self.hang_up(),
            _ if !open => return self.hang_up(),
            Relays::Got(servers) => {
                if let Some((_, offered)) = self.call.as_mut().and_then(|c| c.offer.as_mut()) {
                    *offered = servers;
                }
            }
            Relays::Failed(e) => log_warn!("calls ice-servers: {e}", e = e),
        }
        self.answer(mic, now)
    }

    /// The ringing call is answered here: the worker takes it, with the caller's candidates that came meanwhile.
    fn answer(&mut self, mic: Option<String>, now: Instant) -> Acts {
        let Some(c) = self.call.as_mut().filter(|c| c.ringing_in()) else { return Acts::default() };
        let Some((offer, ice_servers)) = c.offer.take() else { return Acts::default() };
        c.phase = CallPhase::Connecting;
        c.since = now;
        let mut acts = Acts { publish: true, ..Default::default() };
        acts.worker.push(CallCommand::Answer { call: c.number, offer, ice_servers, mic, muted: c.muted, relay_only: !self.direct });
        if !c.inbox.is_empty() {
            acts.worker.push(CallCommand::Candidates { call: c.number, candidates: std::mem::take(&mut c.inbox) });
        }
        acts
    }

    /// Call `number` needs another connection (its worker says so, every few seconds). The network may be another one:
    /// nothing that was open to Orbiters is trusted any more. The caller offers; the friend's side asks it to.
    fn lost(&mut self, number: u64, now: Instant) -> Acts {
        let Some(c) = self.call.as_mut().filter(|c| c.number == number && c.phase == CallPhase::Connected) else { return Acts::default() };
        let first = !std::mem::replace(&mut c.lost, true);
        let mut acts = Acts { publish: first, ..Default::default() };
        if !c.incoming {
            acts.again = c.offers_again(now);
        } else if let Some(id) = c.id.clone() {
            acts.signals.push(Signal::Again { id, body: json!({ "round": c.round + 1, "ask": true }) });
        }
        self.client = None;
        self.stream_failures = 0;
        self.stream_retry_at = None;
        if first {
            // Opened again at once; the one that was ends at its next line.
            self.streaming = None;
        }
        acts
    }

    /// Our call `number`, once the relay servers for its next connection were asked for.
    fn offer_again(&mut self, number: u64, relays: Relays) -> Acts {
        let direct = self.direct;
        let Some(c) = self.current(number).filter(|c| !c.incoming && c.phase == CallPhase::Connected) else { return Acts::default() };
        let ice_servers = match relays {
            Relays::Got(servers) => servers,
            // Calls were closed for this account: that ended it.
            Relays::Denied => return Acts::default(),
            Relays::Failed(e) => {
                log_warn!("calls ice-servers: {e}", e = e);
                if !direct {
                    c.offered_at = None;
                    return Acts::default();
                }
                Vec::new()
            }
        };
        c.round += 1;
        Acts { worker: vec![CallCommand::Again { call: number, round: c.round, step: AgainCommand::Offer { ice_servers } }], ..Default::default() }
    }

    /// The server's `again`: the other side's part of connecting this call again. What belongs to an earlier round does
    /// nothing.
    fn again_event(&mut self, v: &Value, now: Instant) -> Acts {
        let Some(c) = self.call.as_mut().filter(|c| c.phase == CallPhase::Connected) else { return Acts::default() };
        let round = round_of(v);
        let step = if c.incoming {
            match v["offer"].as_str() {
                Some(offer) if round > c.round => {
                    c.round = round;
                    AgainCommand::Answer { offer: offer.to_string(), ice_servers: call::ice_servers(&v["ice_servers"]) }
                }
                _ => return Acts::default(),
            }
        } else if let Some(sdp) = v["answer"].as_str().filter(|_| round == c.round) {
            AgainCommand::RemoteAnswer { sdp: sdp.to_string() }
        } else if v["ask"] == true {
            return Acts { again: c.offers_again(now), ..Default::default() };
        } else {
            return Acts::default();
        };
        Acts { worker: vec![CallCommand::Again { call: c.number, round, step }], ..Default::default() }
    }

    /// This side declines the ringing call, or hangs up.
    fn hang_up(&mut self) -> Acts {
        let Some(c) = &self.call else { return Acts::default() };
        let ending = if c.ringing_in() { Ending::DeclinedHere } else { Ending::Ended };
        self.finish(ending, true)
    }

    fn mute(&mut self, on: bool) -> Acts {
        let Some(c) = self.call.as_mut() else { return Acts::default() };
        c.muted = on;
        let mut acts = Acts { publish: true, ..Default::default() };
        // Before the worker has the call, the muting goes with its start command.
        if c.worker.is_some() {
            acts.worker.push(CallCommand::Mute { call: c.number, on });
        }
        acts
    }

    /// The call is over: the panel says how, the worker hangs up and, when this side ends it (`tell`), Orbiters
    /// hears it (declined when it rang here).
    fn finish(&mut self, ending: Ending, tell: bool) -> Acts {
        let mut acts = Acts { publish: true, ..Default::default() };
        let Some(c) = self.call.take() else { return acts };
        if c.worker.is_some() {
            acts.worker.push(CallCommand::Hangup { call: c.number });
        }
        if let (true, Some(id)) = (tell, c.id.clone()) {
            acts.signals.push(Signal::Close { id, decline: c.ringing_in() });
        }
        acts.say = Some(ending.text(&c.name, c.connected_at.is_some()));
        acts
    }

    /// One event of the server's stream. Those about another call than this one do nothing (an incoming one is
    /// declined: one call at a time).
    fn server_event(&mut self, event: &str, v: &Value, now: Instant) -> Acts {
        let id = v["call"].as_str().unwrap_or_default();
        if id.is_empty() {
            return Acts::default();
        }
        if event == "incoming" {
            return self.incoming(id, v, now);
        }
        let Some(c) = self.call.as_mut().filter(|c| c.id.as_deref() == Some(id)) else { return Acts::default() };
        if event == "again" {
            return self.again_event(v, now);
        }
        let ending = match event {
            "answered" if !c.incoming && c.phase == CallPhase::Calling => {
                c.phase = CallPhase::Connecting;
                c.since = now;
                c.open = true;
                let mut acts = Acts { publish: true, ..Default::default() };
                acts.worker.push(CallCommand::RemoteAnswer { call: c.number, sdp: v["answer"].as_str().unwrap_or_default().to_string() });
                // Our candidates waited for this: the friend took the call.
                if !c.outbox.is_empty() {
                    acts.signals.push(Signal::Candidates { id: id.to_string(), round: 0, candidates: std::mem::take(&mut c.outbox) });
                }
                return acts;
            }
            "candidates" => {
                let list: Vec<IceCandidate> = v["candidates"].as_array().map(|a| a.iter().filter_map(IceCandidate::from_value).collect()).unwrap_or_default();
                if list.is_empty() {
                    return Acts::default();
                }
                let round = round_of(v);
                if round > 0 {
                    let step = AgainCommand::Candidates { candidates: list };
                    return Acts { worker: vec![CallCommand::Again { call: c.number, round, step }], ..Default::default() };
                }
                if c.worker.is_some() && !c.ringing_in() {
                    return Acts { worker: vec![CallCommand::Candidates { call: c.number, candidates: list }], ..Default::default() };
                }
                // It rings here: the worker gets them with the answer.
                c.inbox.extend(list);
                c.inbox.truncate(KEPT_MOST);
                return Acts::default();
            }
            "declined" => Ending::Declined,
            "ended" if c.ringing_in() => Ending::Missed,
            "ended" if v["reason"] == "timeout" => {
                if c.incoming {
                    Ending::Missed
                } else {
                    Ending::Unanswered
                }
            }
            "ended" => Ending::Ended,
            _ => return Acts::default(),
        };
        self.finish(ending, false)
    }

    fn incoming(&mut self, id: &str, v: &Value, now: Instant) -> Acts {
        let offer = v["offer"].as_str().unwrap_or_default();
        if let Some(c) = &self.call {
            if c.id.as_deref() == Some(id) {
                // The same call again (a stream that opened again).
                return Acts::default();
            }
        }
        if self.call.is_some() || offer.is_empty() {
            // One call at a time (and a call without an offer cannot be answered): the caller hears this side is busy.
            return Acts { signals: vec![Signal::Close { id: id.to_string(), decline: true }], ..Default::default() };
        }
        let name = v["from"]["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or_else(|| tr_latin("A friend")).to_string();
        self.numbered += 1;
        let mut c = Call::new(self.numbered, v["from"]["id"].as_str().unwrap_or_default().to_string(), name.clone(), true, now);
        c.id = Some(id.to_string());
        c.offer = Some((offer.to_string(), call::ice_servers(&v["ice_servers"])));
        self.call = Some(c);
        Acts {
            say: Some(fill(tr_latin("{name} is calling. Touch me or press Call to answer."), &[("name", &name)])),
            notice: Some((NoticeKind::Info, tr!("{name} is calling: answer on the N4N0 page, in the SteamVR tab or by touching N4N0.", name = name))),
            publish: true,
            ..Default::default()
        }
    }

    /// One event of the call worker. Those about another call than this one do nothing.
    fn worker_event(&mut self, e: CallEvent, now: Instant) -> Acts {
        match e {
            CallEvent::Ready => Acts::default(),
            CallEvent::Error { call, message } => {
                if call != 0 && self.current(call).is_none() {
                    return Acts::default();
                }
                Acts { notice: Some((NoticeKind::Warning, tr!("Call: {message}", message = message))), ..Default::default() }
            }
            CallEvent::Offer { call, sdp } => match self.current(call).filter(|c| !c.incoming) {
                Some(c) => Acts { signals: vec![Signal::Create { number: call, contact: c.contact.clone(), offer: sdp }], ..Default::default() },
                None => Acts::default(),
            },
            CallEvent::Answer { call, sdp } => {
                let Some(c) = self.current(call).filter(|c| c.incoming) else { return Acts::default() };
                let Some(id) = c.id.clone() else { return Acts::default() };
                c.open = true;
                let mut acts = Acts::default();
                acts.signals.push(Signal::Answer { number: call, id: id.clone(), sdp });
                if !c.outbox.is_empty() {
                    acts.signals.push(Signal::Candidates { id, round: 0, candidates: std::mem::take(&mut c.outbox) });
                }
                acts
            }
            CallEvent::Candidate { call, candidate } => {
                let Some(c) = self.current(call) else { return Acts::default() };
                match (&c.id, c.open) {
                    (Some(id), true) => Acts { signals: vec![Signal::Candidates { id: id.clone(), round: 0, candidates: vec![candidate] }], ..Default::default() },
                    _ => {
                        if c.outbox.len() < KEPT_MOST {
                            c.outbox.push(candidate);
                        }
                        Acts::default()
                    }
                }
            }
            CallEvent::Connected { call } => {
                let Some(c) = self.current(call) else { return Acts::default() };
                c.phase = CallPhase::Connected;
                c.connected_at = Some(now_ms());
                c.since = now;
                Acts { say: Some(fill(tr_latin("On a call with {name}."), &[("name", &c.name)])), publish: true, ..Default::default() }
            }
            CallEvent::Lost { call } => self.lost(call, now),
            CallEvent::Again { call, round, step } => {
                let Some(c) = self.current(call).filter(|c| c.round == round) else { return Acts::default() };
                let Some(id) = c.id.clone() else { return Acts::default() };
                let signal = match step {
                    AgainEvent::Offer { sdp } => Signal::Again { id, body: json!({ "round": round, "offer": sdp }) },
                    AgainEvent::Answer { sdp } => Signal::Again { id, body: json!({ "round": round, "answer": sdp }) },
                    AgainEvent::Candidate { candidate } => Signal::Candidates { id, round, candidates: vec![candidate] },
                    AgainEvent::Connected => {
                        (c.lost, c.offered_at) = (false, None);
                        return Acts { publish: true, ..Default::default() };
                    }
                };
                Acts { signals: vec![signal], ..Default::default() }
            }
            CallEvent::Levels { call, mic, remote } => {
                let Some(c) = self.current(call) else { return Acts::default() };
                // Coarse steps: the meters move, and an unchanged level is not published again.
                let levels = (quantize(mic), quantize(remote));
                let changed = c.levels != levels;
                c.levels = levels;
                Acts { publish: changed, ..Default::default() }
            }
            CallEvent::Ended { call, reason } => {
                if self.current(call).is_none() {
                    return Acts::default();
                }
                let ending = match reason {
                    EndReason::Hangup | EndReason::Closed => Ending::Ended,
                    EndReason::Failed => Ending::Failed,
                    EndReason::Unreachable => Ending::Unreachable,
                };
                self.finish(ending, true)
            }
        }
    }

    /// Worker `number` ended: the call it carried is over.
    fn worker_exit(&mut self, number: u64) -> Acts {
        if !self.call.as_ref().is_some_and(|c| c.worker == Some(number)) {
            return Acts::default();
        }
        let mut acts = self.finish(Ending::Failed, true);
        acts.notice = Some((NoticeKind::Warning, tr("Call: the call worker stopped.").into()));
        acts
    }

    /// Orbiters gave our call `number` its id, or refused it.
    fn created(&mut self, number: u64, answer: Result<String, Ending>) -> Acts {
        match (answer, self.current(number).is_some()) {
            (Ok(id), true) => {
                if let Some(c) = self.current(number) {
                    c.id = Some(id);
                }
                Acts::default()
            }
            // Ended here before Orbiters answered: the friend's ringing ends too.
            (Ok(id), false) => Acts { signals: vec![Signal::Close { id, decline: false }], ..Default::default() },
            (Err(ending), true) => self.finish(ending, false),
            (Err(_), false) => Acts::default(),
        }
    }

    /// A request call `number` needed failed (its answer): the call is over.
    fn signal_failed(&mut self, number: u64) -> Acts {
        if self.current(number).is_none() {
            return Acts::default();
        }
        self.finish(Ending::Failed, true)
    }

    /// A call whose phase lasted too long ends (a ring whose end never came, a connection that never completes).
    fn deadlines(&mut self, now: Instant) -> Acts {
        let Some(c) = &self.call else { return Acts::default() };
        let waited = now.saturating_duration_since(c.since);
        let ending = match c.phase {
            CallPhase::Calling if waited > CALLING_FOR => Ending::Unanswered,
            CallPhase::Ringing if waited > RINGING_FOR => Ending::Missed,
            CallPhase::Connecting if waited > CONNECTING_FOR => Ending::Failed,
            _ => return Acts::default(),
        };
        self.finish(ending, true)
    }
}

/// Which connection of a call an event of the server is about (none: the first).
fn round_of(v: &Value) -> u32 {
    v["round"].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0)
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// What an account that calls leave tells its own server (`api`, with its credential), in the background: the call it
/// had ends there (declined when it was ringing here), and this computer leaves its callable list when it was on it.
fn old_server_leaves(api: Api, token: String, closing: Option<(String, bool)>, available: bool) {
    if closing.is_none() && !available {
        return;
    }
    std::thread::Builder::new().name("calls-leave-old".into()).spawn(move || {
        let agent = orbiters_core::http_agent(Some(Duration::from_secs(5)), Some(Duration::from_secs(10)));
        let auth = format!("Bearer {token}"); // i18n: not shown
        if let Some((id, decline)) = closing {
            let path = format!("n4n0/calls/{id}/{}", if decline { "decline" } else { "end" });
            super::streak::or_log_unless_passing(agent.post(&api.url(&path)).header("Authorization", &auth).send_json(json!({})), "Orbiters could not be told"); // i18n: not shown (a log's line)
        }
        if available {
            super::streak::or_log_unless_passing(agent.delete(&api.url("n4n0/calls/presence")).header("Authorization", &auth).call(), "Orbiters could not be told"); // i18n: not shown (a log's line)
        }
    }).or_log("a thread could not be started");
}

/// A level in twentieths.
fn quantize(level: f32) -> f32 {
    (level.clamp(0.0, 1.0) * 20.0).round() / 20.0
}

fn friends_digest(hashes: &[String]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    hashes.hash(&mut h);
    h.finish()
}

/// Orbiters refused: this VRChat account is not the member's verified link (403 `{"code": "not_linked"}` on calls; a
/// 403 without a code, as a server from before codes answered, counts too). Another 403 (a firewall page, a feature
/// refused) is not "link your VRChat account".
pub(super) fn not_linked(e: &anyhow::Error) -> bool {
    refused_as(e, 403, "not_linked")
}

/// Whether `e` is Orbiters' answer `status` with the contract's `code` (or with no code at all).
fn refused_as(e: &anyhow::Error, status: u16, code: &str) -> bool {
    e.downcast_ref::<ApiError>().is_some_and(|a| a.status == status && a.code.as_deref().is_none_or(|c| c == code))
}

/// The panel's text for the call menu: four contacts around the chosen one, `>` before it.
pub fn menu_text(contacts: &[CallContact], picked: usize) -> String {
    if contacts.is_empty() {
        // Two blocks of the panel (eight cells each on most props): whole within a tenth of a second.
        return tr_latin("No friend online").into();
    }
    let picked = picked.min(contacts.len() - 1);
    let first = (picked / PAGE) * PAGE;
    contacts[first..(first + PAGE).min(contacts.len())]
        .iter()
        .enumerate()
        .map(|(i, c)| format!("{}{}", if first + i == picked { "> " } else { "  " }, c.name))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Which contact a radial at `value` (0 to 1) chooses among `count`.
pub fn pick(value: f32, count: usize) -> usize {
    if count == 0 {
        return 0;
    }
    ((value.clamp(0.0, 1.0) * count as f32) as usize).min(count - 1)
}

/// A request about a call, its answer as JSON (`null` when it has none).
fn post(api: &Api, token: &str, path: &str, body: &Value) -> anyhow::Result<Value> {
    let response = api
        .agent()
        .post(&api.url(path))
        .config()
        .timeout_global(Some(SIGNAL_TIMEOUT))
        .build()
        .header("Authorization", &format!("Bearer {token}"))
        .send_json(body)?;
    if response.status().as_u16() == 204 {
        return Ok(Value::Null);
    }
    Api::json::<Value>(response)
}

/// The relay servers a call is made with.
fn ice_servers(api: &Api, token: &str) -> anyhow::Result<Vec<IceServer>> {
    let response = api
        .agent()
        .get(&api.url("n4n0/calls/ice-servers"))
        .config()
        .timeout_global(Some(ICE_TIMEOUT))
        .build()
        .header("Authorization", &format!("Bearer {token}"))
        .call()?;
    let v: Value = Api::json(response)?;
    Ok(call::ice_servers(&v["ice_servers"]))
}

impl super::Controller {
    /// Starts the presence loop on the cooperative I/O lane (it does nothing while calls are off).
    pub(super) fn start_calls(self: &Shared) {
        self.schedule(
            super::scheduler::Lane::Io,
            "calls",
            |s| (
                Part::of(&s.settings), Part::of(&s.account), s.vrchat.running, s.n4n0.prop_sync.is_some(),
                #[cfg(target_os = "macos")]
                Self::mac_call_account(s),
            ),
            |ctl| {
                if ctl.calls.locked().stop || ctl.quitting.load(std::sync::atomic::Ordering::Relaxed) {
                    return super::scheduler::Step::Done;
                }
                ctl.calls_tick();
                super::scheduler::Step::Wait(ctl.calls_rests())
            },
        );
    }

    #[cfg(target_os = "macos")]
    fn mac_call_account(s: &crate::state::Snapshot) -> Option<(String, vrchat_accounts::Source)> {
        use super::vrchat_link;
        use vrchat_accounts::Source;
        // The signed-in account owns Home's friends. Otherwise trust only the player
        // identified by the log of the game Home started, even with camera sharing off.
        let seen = vrchat_link::seen(s);
        if let Some(user) = seen.session {
            return Some((user.vrchat_id, Source::N4n0));
        }
        let pid = s.launcher.desktop_game?;
        if !matches!(s.vrchat.runs.as_slice(), [run] if run.pid == pid) {
            return None;
        }
        seen.played.map(|p| (p.vrchat_id, Source::VrchatLog))
    }

    #[cfg(target_os = "macos")]
    fn calls_local(&self) -> LocalVrchat {
        let s = self.view();
        let account = Self::mac_call_account(&s);
        let mut friends = std::collections::BTreeSet::new();
        if let (Some((id, vrchat_accounts::Source::N4n0)), orbiters_core::launcher::Source::SignedIn { user_id, .. }) = (&account, &s.launcher.source) {
            if user_id == id {
                friends.extend(s.launcher.everyone().filter(|f| f.id != *id && vrchat_accounts::is_user_id(&f.id)).map(|f| f.id.clone()));
            }
        }
        LocalVrchat { account, friends }
    }

    #[cfg(not(target_os = "macos"))]
    fn calls_local(&self) -> LocalVrchat {
        let log_account = {
            let snap = self.snapshot.locked();
            let w = &snap.vrchat.world;
            w.local_player.as_ref().and_then(|me| w.players.iter().find(|(_, n)| *n == me).map(|(id, _)| id.clone()))
        };
        vrchat_accounts::read(log_account.as_deref())
    }

    /// Signing out of Orbiters (PRIV-7): with the identity that leaves, while it is still there, the call under way is
    /// ended on Orbiters and this computer leaves the callable list; the next tick, signed out, ends the call here. Sent
    /// in the background (sign-out finishes offline too); nothing of the credential is kept for later.
    /// The account calls were for leaves (signed out here or by another tool, another account, another environment).
    /// On this thread, at once, never waiting for the calls' thread: the call under way ends here and its media worker
    /// stops; nothing of it (the friend's name, its id, Hang up) or of the account (`calls_forget_account`) stays for the
    /// next one; the shared 3D view lets go of the account too. Orbiters hears it (the call ended, this computer no longer
    /// callable) with the credential of the account that leaves only: the identity the calls' state was for, or else
    /// `fallback` (signed out before the calls' first look).
    pub(super) fn calls_leave(&self, fallback: Option<Stamp>) {
        // Tests: whose credential was still installed when this ran (the leave goes before the next account's).
        #[cfg(test)]
        {
            let installed = self.account_runtime.lock().unwrap().account.as_ref().map(|a| a.token.clone());
            self.calls.lock().unwrap().left_with = Some(installed);
        }
        let (stamp, closing, was_on, worker, shown) = {
            let mut rt = self.calls.locked();
            let shown = std::mem::take(&mut rt.notices_shown);
            let stamp = rt.identity.take().or(fallback);
            let call = rt.call.take();
            let closing = call.as_ref().and_then(|c| c.id.clone().map(|id| (id, c.ringing_in())));
            let was_on = rt.available_sent.take().is_some();
            rt.streaming = None;
            rt.presence_sent = None;
            // Its queued requests go with it (their stamp would not match the next account's anyway).
            rt.signals = None;
            (stamp, closing, was_on, rt.worker.take(), shown)
        };
        // A friend's name calling this account, on a toast: gone now, not at the end of its time.
        self.retract_notices(shown);
        // Ended by its own handle, never waiting on it here (this may be a service's command handler).
        if let Some(worker) = worker {
            worker.end_now();
        }
        self.calls_forget_account();
        self.shared_depart();
        if let Some((base, token)) = stamp {
            old_server_leaves(Api::at(&base), token, closing, was_on);
        }
    }

    /// Calls stop (the app quits): the call worker ends, the call under way ends for the friend too, and this
    /// computer leaves the callable list.
    pub(super) fn calls_stop(self: &Shared) {
        let (api, was_on, worker, call_id) = {
            let mut rt = self.calls.locked();
            rt.stop = true;
            rt.streaming = None;
            rt.signals = None;
            let call_id = rt.call.take().and_then(|c| c.id);
            (self.account_api(), rt.available_sent.is_some(), rt.worker.take(), call_id)
        };
        // Its end waits a moment for the process: not under the lock.
        drop(worker);
        let Some((api, token)) = api else { return };
        // Quitting never waits long on the network: Orbiters drops a presence that stopped coming anyway.
        let (done, wait) = mpsc::channel();
        std::thread::Builder::new().name("calls-leave".into()).spawn(move || {
            let agent = orbiters_core::http_agent(Some(Duration::from_secs(2)), Some(Duration::from_secs(3)));
            let auth = format!("Bearer {token}"); // i18n: not shown
            if let Some(id) = call_id {
                super::streak::or_log_unless_passing(agent.post(&api.url(&format!("n4n0/calls/{id}/end"))).header("Authorization", &auth).send_json(json!({})), "Orbiters could not be told"); // i18n: not shown (a log's line)
            }
            if was_on {
                super::streak::or_log_unless_passing(agent.delete(&api.url("n4n0/calls/presence")).header("Authorization", &auth).call(), "Orbiters could not be told"); // i18n: not shown (a log's line)
            }
            let _ = done.send(());
        }).or_log("a thread could not be started");
        let _ = wait.recv_timeout(Duration::from_secs(4));
    }

    /// Calls now go to `api` with `token`: when that is another server or account than the state was for, the other
    /// one is told this member is gone (its presence), a call under way ends, and its contacts, presence and stream are
    /// forgotten, so that no contact of one environment or account can be called in the other (audit F25).
    fn calls_follow_identity(self: &Shared, api: &Api, token: &str) {
        let now = (api.url(""), token.to_string());
        let held = self.calls.locked().identity.clone();
        match held {
            Some(held) if held == now => return,
            // Another account: the one before leaves first (its call ends here at once and on the server it was made on,
            // with the credential it was made with: never as a hang-up of the new account, PRIV-7/CORE2-3).
            Some(_) => self.calls_leave(None),
            // From nobody (after a sign-out, or at start): nothing to tell any server, but nothing read before stays.
            None => {
                let call = self.calls.locked().call.take();
                drop(call);
                self.calls_forget_account();
            }
        }
        self.calls.locked().identity = Some(now);
    }

    /// What was read and shown for an account goes with it (another account, or none): this computer's VRChat account
    /// and friends are read again before anything is reported for the next one, the friends to call and the link screen
    /// go, and N4N0's call menu closes. Published at once.
    pub(super) fn calls_forget_account(&self) {
        let menu_was_open = std::mem::take(&mut self.calls.locked().menu_open);
        if menu_was_open {
            self.n4n0.command(crate::ipc::N4n0Command::HidePanel);
        }
        self.calls_publish(|rt| {
            rt.local = LocalVrchat::default();
            rt.local_read = None;
            rt.friend_hashes.clear();
            rt.friends_digest = 0;
            rt.contacts.clear();
            rt.contacts_read = None;
            rt.contacts_known = false;
            rt.presence_sent = None;
            rt.presence_retry_at = None;
            rt.available_sent = None;
            rt.friends_sent = None;
            rt.link = CallLink::default();
            rt.streaming = None;
            rt.stream_failures = 0;
            rt.stream_retry_at = None;
            rt.picked = 0;
        });
    }

    /// The account signed in changed (read again, signed in, another environment): the calls' state follows it now,
    /// not at the next look, so nothing of the account before is shown or sent for the new one.
    pub(super) fn calls_account_changed(self: &Shared) {
        match self.account_api() {
            Some((api, token)) => {
                self.calls_follow_identity(&api, &token);
                self.shared_follow_account();
            }
            // Signed out by another tool: the account leaves as it does here.
            None => self.calls_leave(None),
        }
    }

    /// Whether `stamp` is the identity signed in now (its server's address and its credential).
    pub(super) fn calls_current(&self, stamp: &Stamp) -> bool {
        self.calls_identity().is_some_and(|(_, api, token)| api.url("") == stamp.0 && token == stamp.1)
    }

    /// The API and credential for calls (signed in), through the client kept for the server.
    fn calls_api(self: &Shared) -> Option<(Api, String)> {
        let (fresh, token) = self.account_api()?;
        let mut rt = self.calls.locked();
        if !rt.client.as_ref().is_some_and(|c| c.url("") == fresh.url("")) {
            rt.client = Some(fresh);
        }
        rt.client.clone().map(|api| (api, token))
    }

    /// How long until the next look: two seconds while a call is under way or a stream that is not wanted ends, else until what
    /// is said or asked again is due; with neither an account nor calls, until that changes.
    fn calls_rests(&self) -> Option<Duration> {
        const TURN: Duration = Duration::from_secs(2);
        let asked = self.calls_access_wait();
        let on = self.calls_open() && self.with_settings(|s| s.n4n0.enabled && s.n4n0.calls && s.consent.friends) && self.account_api().is_some();
        let available = on && self.calls_available();
        let rt = self.calls.locked();
        if rt.stop || rt.call.is_some() || rt.available_sent.is_some() && !on {
            return Some(TURN);
        }
        let mut due = asked;
        if on {
            due = sooner(due, Some(until(rt.local_read, FRIENDS_EVERY)));
            if rt.local.account.is_some() {
                due = sooner(due, Some(rt.presence_wait(Instant::now(), available)));
            }
            if matches!(rt.link, CallLink::Linked { .. }) {
                if rt.available_sent == Some(true) {
                    due = sooner(due, Some(until(rt.contacts_read, CONTACTS_EVERY)));
                }
                if rt.streaming.is_none() {
                    due = sooner(due, Some(rt.stream_retry_at.map_or(Duration::ZERO, |at| at.saturating_duration_since(Instant::now()))));
                }
            }
        } else if rt.streaming.is_some() && !self.shared_view_wants_stream() {
            due = Some(TURN);
        }
        // (One that came due while it was looked at: at the next turn, as ever.)
        due.map(|due| due.max(TURN))
    }

    fn calls_available(&self) -> bool {
        let snap = self.snapshot.locked();
        snap.vrchat.running && snap.n4n0.prop_sync.is_some()
    }

    /// The friends' codes of calls are to go from Orbiters (one list for the member, whichever computer sent it), and this computer leaves. Whether
    /// Orbiters heard it: it answers also when calls are off for the member.
    pub(super) fn calls_forget_friends(&self, api: &Api, token: &str) -> bool {
        self.calls.locked().friends_sent = None;
        let agent = orbiters_core::http_agent(Some(Duration::from_secs(5)), Some(Duration::from_secs(10)));
        let answer = agent.delete(&api.url("n4n0/calls/presence?forget=true")).header("Authorization", &format!("Bearer {token}")).call();
        super::friend_codes::heard(match answer {
            Ok(r) => r.status().as_u16(),
            Err(ureq::Error::StatusCode(status)) => status,
            Err(_) => 0,
        })
    }

    fn calls_tick(self: &Shared) {
        let settings = self.settings();
        // Whether this account has N4N0 calls, asked again when it is time to (whatever the setting: Call's tile shows it).
        self.calls_access_refresh();
        let open = self.calls_open();
        let on = open && settings.n4n0.enabled && settings.n4n0.calls && settings.consent.friends;
        // A phase that lasted too long ends.
        {
            let mut rt = self.calls.locked();
            let acts = rt.deadlines(Instant::now());
            self.calls_act(rt, acts);
        }
        let account = if on { self.calls_api() } else { None };
        if let Some((api, token)) = &account {
            self.calls_follow_identity(api, token);
        }
        let Some((api, token)) = account else {
            let was = {
                let mut rt = self.calls.locked();
                // No calls any more: the stream ends at its next line (unless the shared 3D view keeps it,
                // `controller/shared_view.rs`), a call under way ends.
                if !self.shared_view_wants_stream() {
                    rt.streaming = None;
                }
                let was = rt.available_sent.take().is_some();
                if rt.call.is_some() {
                    let acts = rt.hang_up();
                    self.calls_act(rt, acts);
                }
                was
            };
            if was {
                if let Some((api, token)) = self.account_api() {
                    let agent = orbiters_core::http_agent(Some(Duration::from_secs(5)), Some(Duration::from_secs(10)));
                    super::streak::or_log_unless_passing(agent.delete(&api.url("n4n0/calls/presence")).header("Authorization", &format!("Bearer {token}")).call(), "Orbiters could not be told"); // i18n: not shown (a log's line)
                }
            }
            let link = if !open {
                CallLink::ComingSoon
            } else if !on {
                CallLink::Off
            } else {
                CallLink::SignedOut
            };
            self.calls_publish(|rt| {
                rt.link = link.clone();
                rt.contacts.clear();
                rt.contacts_known = false;
            });
            return;
        };
        // This computer's VRChat account and friends.
        let read_due = self.calls.locked().local_read.is_none_or(|t| t.elapsed() >= FRIENDS_EVERY);
        // A sign-in, a different player or a sign-out cannot wait for the five-minute friends refresh.
        #[cfg(target_os = "macos")]
        let read_due = read_due || {
            let account = Self::mac_call_account(&self.view());
            self.calls.locked().local.account != account
        };
        if read_due {
            let local = self.calls_local();
            // Hashed once per read, not at every tick (up to 5000 of them).
            let hashes: Vec<String> = local.friends.iter().take(FRIENDS_MOST).map(|f| vrchat_accounts::friend_hash(f)).collect();
            let digest = friends_digest(&hashes);
            let mut rt = self.calls.locked();
            #[cfg(target_os = "macos")]
            if rt.local.account.as_ref().map(|a| &a.0) != local.account.as_ref().map(|a| &a.0) {
                rt.friends_sent = None;
                rt.contacts.clear();
                rt.contacts_known = false;
                rt.contacts_read = None;
                rt.link = CallLink::NoAccount;
            }
            rt.local = local;
            rt.local_read = Some(Instant::now());
            rt.friend_hashes = hashes;
            rt.friends_digest = digest;
        }
        let Some((account, source)) = self.calls.locked().local.account.clone() else {
            self.calls_publish(|rt| {
                rt.link = CallLink::NoAccount;
                rt.streaming = None;
            });
            return;
        };
        let available = self.calls_available();
        let (due, friends) = {
            let rt = self.calls.locked();
            let changed = rt.friends_sent != Some(rt.friends_digest);
            let due = rt.presence_wait(Instant::now(), available).is_zero();
            (due, changed.then(|| (rt.friend_hashes.clone(), rt.friends_digest)))
        };
        // What this look sends and reads is for this identity only (an account switch meanwhile drops the answers).
        let stamp: Stamp = (api.url(""), token.clone());
        if due {
            let mut body = json!({ "available": available, "vrchat_id": account });
            if let Some((hashes, _)) = &friends {
                body["friends"] = json!(hashes);
                body["friends_changed"] = json!(true);
            }
            let answer = api
                .agent()
                .put(&api.url("n4n0/calls/presence"))
                .config()
                .timeout_global(Some(SIGNAL_TIMEOUT))
                .build()
                .header("Authorization", &format!("Bearer {token}"))
                .send_json(&body);
            if friends.is_some() {
                self.friend_codes_sent();
            }
            if !self.calls_current(&stamp) {
                return;
            }
            let delay = answer.as_ref().map_or(PRESENCE_EVERY, |response| {
                retry_delay(response.status().as_u16(), response.headers().get("retry-after").and_then(|v| v.to_str().ok()))
            });
            match answer.map_err(anyhow::Error::from).and_then(Api::json::<Value>) {
                Ok(v) => {
                    let mut rt = self.calls.locked();
                    if rt.identity.as_ref() != Some(&stamp) {
                        return;
                    }
                    rt.presence_sent = Some(Instant::now());
                    rt.presence_retry_at = None;
                    CALLS_PRESENCE.answered();
                    rt.available_sent = Some(available);
                    if let Some((_, digest)) = friends {
                        rt.friends_sent = Some(digest);
                    }
                    if v["friends_known"] == json!(false) {
                        rt.friends_sent = None;
                    }
                    rt.link = CallLink::Linked { account: account.clone() };
                }
                // The account has not N4N0 calls (switched off since): closed here at once, the next look says so.
                Err(e) if super::calls_access::not_enabled(&e) => {
                    self.calls.locked().presence_sent = Some(Instant::now());
                    self.calls_access_denied(&token);
                    return;
                }
                Err(e) => {
                    let refused = not_linked(&e);
                    let mut rt = self.calls.locked();
                    if rt.identity.as_ref() != Some(&stamp) {
                        return;
                    }
                    rt.presence_failed(Instant::now(), delay);
                    if refused {
                        rt.link = CallLink::NotLinked { account: account.clone(), source: source.name().to_string() };
                    } else if !super::account::refused_credential(&e) {
                        // A 502 while Orbiters' server restarts is said only when it lasts (batch 1209).
                        CALLS_PRESENCE.failed(&e);
                    }
                    drop(rt);
                    self.orbiters_refused(&e, &token);
                }
            }
        }
        let linked = matches!(self.calls.locked().link, CallLink::Linked { .. });
        if !linked {
            self.calls_publish(|rt| rt.streaming = None);
            return;
        }
        self.calls_stream(&api, &token);
        let contacts_due = self.calls.locked().contacts_read.is_none_or(|t| t.elapsed() >= CONTACTS_EVERY);
        if contacts_due && available {
            let answer = api
                .agent()
                .get(&api.url("n4n0/calls/contacts"))
                .config()
                .timeout_global(Some(SIGNAL_TIMEOUT))
                .build()
                .header("Authorization", &format!("Bearer {token}"))
                .call();
            match answer.map_err(anyhow::Error::from).and_then(Api::json::<Value>) {
                Ok(v) => {
                    let contacts: Vec<CallContact> = v["contacts"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|c| Some(CallContact { id: c["id"].as_str()?.to_string(), name: c["name"].as_str()?.to_string() })).collect())
                        .unwrap_or_default();
                    CALLS_CONTACTS.answered();
                    if !self.calls_take_contacts(&stamp, contacts) {
                        return;
                    }
                }
                Err(e) => {
                    // Asked again after the usual wait, not at every tick (verify A, contacts refused).
                    self.calls.locked().contacts_read = Some(Instant::now());
                    if super::calls_access::not_enabled(&e) {
                        self.calls_access_denied(&token);
                        return;
                    }
                    // Offline, a timeout, Orbiters restarting (production 12-13): a warning once that lasted, or for anything else.
                    if CALLS_CONTACTS.warns(&e) {
                        log_warn!("calls contacts: {e:#}", e = e);
                    } else {
                        log_info!("calls contacts: {e:#}", e = e);
                    }
                }
            }
        }
        self.calls_publish(|_| {});
    }

    /// Keeps the event stream open on a thread of its own: opened again (for this credential) when it ended,
    /// failed or went silent, after a pause that grows while it keeps failing.
    pub(super) fn calls_stream(self: &Shared, api: &Api, token: &str) {
        let number = {
            let mut rt = self.calls.locked();
            if rt.streaming.as_ref().is_some_and(|(_, t)| t != token) {
                // Another account: that stream ends at its next line.
                rt.streaming = None;
            }
            if rt.streaming.is_some() || rt.stream_retry_at.is_some_and(|t| Instant::now() < t) {
                return;
            }
            rt.streams += 1;
            let number = rt.streams;
            rt.streaming = Some((number, token.to_string()));
            number
        };
        let ctl = self.clone();
        let (api, token) = (api.clone(), token.to_string());
        std::thread::Builder::new().name("calls-events".into()).spawn(move || {
            let opened = Instant::now();
            let result = ctl.calls_events(&api, &token, number);
            let mut rt = ctl.calls.locked();
            if rt.streaming.as_ref().is_some_and(|(n, _)| *n == number) {
                rt.streaming = None;
            }
            // The log says whether it answered; the pause goes by how long it lived (Astra 1214 #4). The stream ends at every
            // restart of Orbiters' server: opened again quietly (batch 1209).
            match &result {
                Ok(true) => CALLS_EVENTS.answered(),
                Err(e) if !super::account::refused_credential(e) => CALLS_EVENTS.failed(e),
                _ => {}
            }
            let pause = super::event_stream::retry_pause(&mut rt.stream_failures, opened.elapsed(), STREAM_RETRY, STREAM_RETRY_MOST);
            rt.stream_retry_at = Some(Instant::now() + pause);
            drop(rt);
            if let Err(e) = &result {
                ctl.orbiters_refused(e, &token);
            }
            // Opened again when its time comes.
            ctl.rests.wake("calls");
        });
    }

    /// Reads the server's event stream until it ends, fails, stays silent past [`STREAM_IDLE`] or is replaced. True
    /// when it delivered something.
    fn calls_events(self: &Shared, api: &Api, token: &str, number: u64) -> anyhow::Result<bool> {
        let still = || {
            let rt = self.calls.locked();
            !rt.stop && rt.streaming.as_ref().is_some_and(|(n, _)| *n == number)
        };
        super::event_stream::follow(&api.url("n4n0/calls/events"), token, STREAM_IDLE, EVENT_MOST, still, |event, data| {
            // A stream of the account before (switched since): it ends here, its events reach nobody.
            if !self.calls_current(&(api.url(""), token.to_string())) {
                return false;
            }
            let value: Value = serde_json::from_str(data).unwrap_or(Value::Null);
            self.on_call_event(event, value, token);
            true
        })
    }

    /// One event of the server's stream.
    /// One event of the stream opened with credential `token`.
    fn on_call_event(self: &Shared, event: &str, v: Value, token: &str) {
        // Only for the credential signed in now: an event of the account before reaches nobody (the shared 3D view's
        // neither).
        if self.calls_identity().is_none_or(|(_, _, current)| current != token) {
            return;
        }
        // Orbiters closed calls for this credential (the feature switched off): closed here at once.
        if event == "calls_closed" {
            self.calls_access_denied(token);
            return;
        }
        // A VPM listing of Orbiters changed (a release published): the Unity projects tab looks at Orbiters' listings again now.
        if event == "vpm_listing_changed" {
            self.update(|s| s.listings_changed = s.listings_changed.wrapping_add(1));
            return;
        }
        // Something shared with the member (a 3D picture, a picture): read at once (controller/shared_inbox.rs).
        if event == "capture_shared" {
            self.shared_inbox_told();
            return;
        }
        // The Orbiters team answered, or something of what the member sent changed (controller/feedback_news.rs).
        if event == "feedback_changed" {
            self.feedback_ask();
            return;
        }
        // The shared 3D view's events come on the same stream.
        if event.starts_with("share_") {
            self.shared_view_event(event, &v);
            return;
        }
        // Nothing of a call reaches an account without N4N0 calls (Orbiters sends it none either).
        if !self.calls_open() {
            return;
        }
        let mut rt = self.calls.locked();
        let acts = rt.server_event(event, &v, Instant::now());
        self.calls_act(rt, acts);
    }

    /// One event of the call worker.
    fn on_call_worker(self: &Shared, e: CallEvent) {
        let mut rt = self.calls.locked();
        let acts = rt.worker_event(e, Instant::now());
        self.calls_act(rt, acts);
    }

    /// Worker `number`'s output ended: it is gone, and so is the call it carried.
    fn on_call_worker_exit(self: &Shared, number: u64) {
        let mut rt = self.calls.locked();
        let gone = if rt.worker.as_ref().is_some_and(|w| w.number == number) { rt.worker.take() } else { None };
        let acts = rt.worker_exit(number);
        self.calls_act(rt, acts);
        drop(gone);
    }

    /// Does what a change of the calls asks: the worker's commands and the requests to Orbiters in order, under the
    /// lock (so two threads' changes never cross), then what the panel says and the published status.
    fn calls_act(self: &Shared, mut rt: MutexGuard<'_, CallsRuntime>, mut acts: Acts) {
        let mut gone = Vec::new();
        let mut said = Vec::new();
        let mut notices = Vec::new();
        let mut publish = false;
        let again = acts.again.take();
        loop {
            let mut next = None;
            for command in std::mem::take(&mut acts.worker) {
                if let Err(e) = self.calls_send(&mut rt, &command, &mut gone) {
                    notices.push((NoticeKind::Error, e));
                    // Nothing carries the call it starts.
                    if command.call().is_some_and(|n| rt.current(n).is_some()) {
                        next = Some(rt.finish(Ending::Failed, true));
                    }
                    break;
                }
            }
            for signal in std::mem::take(&mut acts.signals) {
                self.calls_signal(&mut rt, signal);
            }
            said.extend(acts.say.take());
            notices.extend(acts.notice.take());
            publish |= acts.publish;
            match next {
                Some(more) => acts = more,
                None => break,
            }
        }
        drop(rt);
        drop(gone);
        if let Some(number) = again {
            let ctl = self.clone();
            orbiters_core::threads::start("call-again", move || {
                let relays = ctl.relays();
                let mut rt = ctl.calls.locked();
                let acts = rt.offer_again(number, relays);
                ctl.calls_act(rt, acts);
            });
        }
        // A call that began elsewhere (a command, an event) has its phases' times to look at.
        if super::scheduler::current_task() != Some("calls") && std::thread::current().name() != Some("calls") {
            self.rests.wake("calls");
        }
        for text in said {
            self.n4n0_say(&text);
        }
        for (kind, message) in notices {
            {
                let mut rt = self.calls.locked();
                rt.notices_shown.push(message.clone());
                let excess = rt.notices_shown.len().saturating_sub(8);
                rt.notices_shown.drain(..excess);
            }
            self.notify(kind, message);
        }
        if publish {
            self.calls_publish(|_| {});
        }
    }

    /// Sends `command` to the call worker. A command that starts a call starts the worker when there is none, and
    /// goes to a new one when the current one cannot be written to (it ended); another command is lost with the
    /// call it was for, whose end the old worker's exit reports. The workers that went are left in `gone`, to be
    /// dropped once the lock is let go.
    fn calls_send(self: &Shared, rt: &mut CallsRuntime, command: &CallCommand, gone: &mut Vec<Worker>) -> Result<(), String> {
        let starts = matches!(command, CallCommand::Offer { .. } | CallCommand::Answer { .. });
        for _ in 0..2 {
            if rt.worker.is_none() {
                if !starts {
                    return Ok(());
                }
                rt.workers += 1;
                match Worker::spawn(self.clone(), rt.workers) {
                    Ok(w) => rt.worker = Some(w),
                    Err(e) => return Err(format!("{e:#}")),
                }
            }
            let w = rt.worker.as_mut().expect("there is one");
            match w.send(command) {
                Ok(()) => {
                    let number = w.number;
                    if starts {
                        if let Some(c) = command.call().and_then(|n| rt.current(n)) {
                            c.worker = Some(number);
                        }
                    }
                    return Ok(());
                }
                Err(e) => {
                    log_warn!("call worker: {e}", e = e);
                    gone.extend(rt.worker.take());
                    if !starts {
                        return Ok(());
                    }
                }
            }
        }
        Err(tr("The call worker could not be started.").into())
    }

    /// Hands a request to the thread that sends them (started when there is none; none once calls stopped).
    fn calls_signal(self: &Shared, rt: &mut CallsRuntime, signal: Signal) {
        if rt.stop {
            return;
        }
        // Stamped with the identity the call state is for: sent with that credential or not at all.
        let Some(stamp) = rt.identity.clone() else { return };
        let signal = match &rt.signals {
            Some(tx) => match tx.send((stamp, signal)) {
                Ok(()) => return,
                Err(mpsc::SendError(s)) => s,
            },
            None => (stamp, signal),
        };
        let (tx, rx) = mpsc::channel();
        let ctl = self.clone();
        if std::thread::Builder::new().name("call-signals".into()).spawn(move || ctl.calls_signals(rx)).is_ok() {
            let _ = tx.send(signal);
            rt.signals = Some(tx);
        }
    }

    /// The requests about calls, in order; a call's candidates that come within [`BATCH`] go in one request.
    fn calls_signals(self: &Shared, rx: mpsc::Receiver<(Stamp, Signal)>) {
        let mut carried: Option<(Stamp, Signal)> = None;
        loop {
            let (stamp, signal) = match carried.take() {
                Some(s) => s,
                None => match rx.recv() {
                    Ok(s) => s,
                    Err(_) => return,
                },
            };
            // Made for another identity than the one signed in now (an account switch while it waited): dropped. Signed
            // out: nothing can be sent (and the call cannot go on either).
            if !self.calls_current(&stamp) {
                continue;
            }
            let Some((api, token)) = self.calls_api().filter(|(api, token)| api.url("") == stamp.0 && *token == stamp.1) else { continue };
            match signal {
                Signal::Candidates { id, round, mut candidates } => {
                    let until = Instant::now() + BATCH;
                    loop {
                        match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
                            Ok((more_stamp, Signal::Candidates { id: more_id, round: more_round, candidates: more })) if more_id == id && more_round == round && more_stamp == stamp => {
                                candidates.extend(more)
                            }
                            Ok(other) => {
                                carried = Some(other);
                                break;
                            }
                            Err(_) => break,
                        }
                    }
                    let mut body = json!({ "candidates": candidates });
                    if round > 0 {
                        body["round"] = json!(round);
                    }
                    if let Err(e) = post(&api, &token, &format!("n4n0/calls/{id}/candidates"), &body) {
                        log_warn!("calls candidates: {e:#}", e = e);
                        if super::calls_access::not_enabled(&e) {
                            self.calls_access_denied(&token);
                        }
                    }
                }
                Signal::Create { number, contact, offer } => {
                    let answer = match post(&api, &token, "n4n0/calls", &json!({ "contact": contact, "offer": offer })) {
                        Ok(v) => v["call"].as_str().filter(|id| !id.is_empty()).map(str::to_string).ok_or(Ending::Failed),
                        Err(e) if refused_as(&e, 409, "busy") => Err(Ending::Busy),
                        Err(e) if super::calls_access::not_enabled(&e) => {
                            if self.calls_access_denied(&token) {
                                self.notify(NoticeKind::Info, tr(super::calls_access::CALLS_SOON_TOLD));
                            }
                            Err(Ending::Failed)
                        }
                        Err(e) => {
                            log_warn!("calls n4n0/calls: {e:#}", e = e);
                            self.notify(NoticeKind::Warning, tr!("Call: {message}", message = e));
                            Err(Ending::Failed)
                        }
                    };
                    let mut rt = self.calls.locked();
                    let acts = rt.created(number, answer);
                    self.calls_act(rt, acts);
                }
                Signal::Answer { number, id, sdp } => {
                    if let Err(e) = post(&api, &token, &format!("n4n0/calls/{id}/answer"), &json!({ "answer": sdp })) {
                        log_warn!("calls answer: {e:#}", e = e);
                        if super::calls_access::not_enabled(&e) {
                            if self.calls_access_denied(&token) {
                                self.notify(NoticeKind::Info, tr(super::calls_access::CALLS_SOON_TOLD));
                            }
                        } else {
                            self.notify(NoticeKind::Warning, tr!("Call: {message}", message = e));
                        }
                        let mut rt = self.calls.locked();
                        let acts = rt.signal_failed(number);
                        self.calls_act(rt, acts);
                    }
                }
                Signal::Again { id, body } => {
                    if let Err(e) = post(&api, &token, &format!("n4n0/calls/{id}/again"), &body) {
                        log_warn!("calls again: {e:#}", e = e);
                        if super::calls_access::not_enabled(&e) {
                            self.calls_access_denied(&token);
                        }
                    }
                }
                Signal::Close { id, decline } => {
                    let path = format!("n4n0/calls/{id}/{}", if decline { "decline" } else { "end" });
                    if let Err(e) = post(&api, &token, &path, &json!({})) {
                        log_warn!("calls {path}: {e:#}", path = path, e = e);
                    }
                }
            }
        }
    }

    /// Says why calls cannot be used here when they are not open to this account (`controller/calls_access.rs`): every
    /// way into a call asks this first. True when they are open.
    fn calls_open_or_say(self: &Shared) -> bool {
        if self.calls_open() {
            return true;
        }
        self.notify(NoticeKind::Info, tr(super::calls_access::CALLS_SOON_TOLD));
        false
    }

    /// Calls a contact (the window, the overlay or N4N0's menu).
    pub fn call_contact(self: &Shared, contact: String) {
        if !self.calls_open_or_say() {
            return;
        }
        let (number, name) = {
            let mut rt = self.calls.locked();
            let Some(name) = rt.contacts.iter().find(|c| c.id == contact).map(|c| c.name.clone()) else {
                drop(rt);
                self.notify(NoticeKind::Warning, tr("This friend cannot be called right now."));
                return;
            };
            let Some(number) = rt.dial(&contact, &name, Instant::now()) else { return };
            rt.menu_open = false;
            (number, name)
        };
        self.calls_publish(|_| {});
        self.n4n0_say(&fill(tr_latin("Calling {name}…"), &[("name", &name)]));
        let whose = self.calls_identity().map(|(w, ..)| w);
        let ctl = self.clone();
        orbiters_core::threads::start("call-contact", move || {
            let relays = ctl.relays();
            // Checked again once the relays came: the same identity, calls still open to it.
            let open = ctl.calls_still_open_to(&whose);
            let signed_in = ctl.account_api().is_some();
            let (mic, direct) = ctl.with_settings(|s| (s.n4n0.mic_device.clone(), s.n4n0.direct_calls));
            let mic = ctl.voice_microphone(&mic);
            let mut rt = ctl.calls.locked();
            rt.direct = direct;
            let acts = rt.dial_with_relays(number, relays, open, signed_in, mic);
            ctl.calls_act(rt, acts);
        });
    }

    /// Answers the ringing call.
    /// Answers the ringing call `number`, the one its surface showed; another one rings on.
    pub fn call_answer(self: &Shared, number: u64) {
        if !self.calls_open_or_say() {
            return;
        }
        let (mic, direct) = self.with_settings(|s| (s.n4n0.mic_device.clone(), s.n4n0.direct_calls));
        let mic = self.voice_microphone(&mic);
        let mut rt = self.calls.locked();
        if !rt.call.as_ref().is_some_and(|c| c.number == number && c.ringing_in()) {
            return;
        }
        rt.direct = direct;
        let without_relays = rt.call.as_ref().filter(|c| c.ringing_in()).and_then(|c| c.offer.as_ref()).is_some_and(|(_, servers)| servers.is_empty());
        if without_relays && !direct {
            // The call came without relay servers: this side asks for its own first (not on this thread, which may
            // be the one OSC arrives on). The answer is for this call, pressed by this identity.
            drop(rt);
            let whose = self.calls_identity().map(|(w, ..)| w);
            let ctl = self.clone();
            orbiters_core::threads::start("call-answer", move || {
                let relays = ctl.relays();
                let open = ctl.calls_still_open_to(&whose);
                let mut rt = ctl.calls.locked();
                let acts = rt.answer_with_relays(number, relays, open, mic, Instant::now());
                ctl.calls_act(rt, acts);
            });
            return;
        }
        let acts = rt.answer(mic, Instant::now());
        self.calls_act(rt, acts);
    }

    /// Declines the ringing call `number`, or hangs it up; another one goes on.
    pub fn call_end(self: &Shared, number: u64) {
        let mut rt = self.calls.locked();
        if !rt.call.as_ref().is_some_and(|c| c.number == number) {
            return;
        }
        let acts = rt.hang_up();
        self.calls_act(rt, acts);
    }

    pub fn call_mute(self: &Shared, number: u64, on: bool) {
        let mut rt = self.calls.locked();
        if !rt.call.as_ref().is_some_and(|c| c.number == number) {
            return;
        }
        let acts = rt.mute(on);
        self.calls_act(rt, acts);
    }

    // ---- N4N0's Call menu (avatar parameters, contracts N4N0/Call/*) ----

    /// `N4N0/Call/Menu` pressed: the contacts on the panel, or off it.
    pub(super) fn calls_menu(self: &Shared) {
        // Not open to this account: N4N0's panel says so, and no list opens.
        if !self.calls_open() {
            self.calls.locked().menu_open = false;
            // The panel's letters (no Japanese) and its width: the short words.
            self.n4n0_say_quick(tr_latin(orbiters_n4n0_core::menu::CALLS_SOON_WHY));
            return;
        }
        let (open, text) = {
            let mut rt = self.calls.locked();
            rt.menu_open = !rt.menu_open;
            (rt.menu_open, menu_text(&rt.contacts, rt.picked))
        };
        if open {
            // The owner opened it to pick from: it shows at once (Docs/n4n0-calls.md, Call menu).
            self.n4n0_say_quick(&text);
        } else {
            self.n4n0_command(crate::ipc::N4n0Command::HidePanel);
        }
        self.calls_publish(|_| {});
    }

    /// `N4N0/Call/Pick` moved.
    pub(super) fn calls_pick(self: &Shared, value: f32) {
        if !self.calls_open() {
            return;
        }
        let text = {
            let mut rt = self.calls.locked();
            let picked = pick(value, rt.contacts.len());
            if picked == rt.picked || !rt.menu_open {
                rt.picked = picked;
                None
            } else {
                rt.picked = picked;
                Some(menu_text(&rt.contacts, picked))
            }
        };
        if let Some(text) = text {
            self.n4n0_say_quick(&text);
        }
        self.calls_publish(|_| {});
    }

    /// `N4N0/Call/Go` (or a touch while it rings): answers a ringing call, or calls the chosen contact.
    pub(super) fn calls_go(self: &Shared) -> bool {
        // Not open to this account: the touch is N4N0's own (no call rings, no list is open).
        if !self.calls_open() {
            return false;
        }
        let (ringing, chosen) = {
            let rt = self.calls.locked();
            let ringing = rt.call.as_ref().filter(|c| c.ringing_in()).map(|c| c.number);
            let chosen = (rt.menu_open && rt.call.is_none()).then(|| rt.contacts.get(rt.picked).map(|c| c.id.clone())).flatten();
            (ringing, chosen)
        };
        if let Some(number) = ringing {
            self.call_answer(number);
            return true;
        }
        if let Some(id) = chosen {
            self.call_contact(id);
            return true;
        }
        false
    }

    /// Whether a call rings for this member (touching N4N0 answers it).
    pub(super) fn call_ringing_in(&self) -> bool {
        self.calls.locked().call.as_ref().is_some_and(Call::ringing_in)
    }

    /// Calls were closed for this account (`calls_access_denied`): a call under way ends (the other side is told), the
    /// friends to call go, and everything shows "Coming soon" now rather than at the next look; N4N0's call menu, when
    /// it was open on the panel, goes too.
    /// Only the state of credential `token` is cleared, in one change under the lock: if the calls' state is already
    /// another account's (switched since the refusal was received), nothing of it is touched.
    pub(super) fn calls_closed_here(self: &Shared, token: &str) {
        let menu_was_open = {
            let mut rt = self.calls.locked();
            if rt.identity.as_ref().is_some_and(|(_, held)| held != token) {
                return;
            }
            let menu_was_open = std::mem::take(&mut rt.menu_open);
            let acts = if rt.call.is_some() { rt.hang_up() } else { Acts::default() };
            rt.link = CallLink::ComingSoon;
            rt.contacts.clear();
            rt.contacts_read = None;
            rt.contacts_known = false;
            rt.available_sent = None;
            rt.presence_sent = None;
            self.calls_act(rt, acts);
            menu_was_open
        };
        if menu_was_open {
            self.n4n0_command(crate::ipc::N4n0Command::HidePanel);
        }
        self.calls_publish(|_| {});
    }

    /// Friends to call read with `stamp`: shown only while that is still the identity signed in, and the one the calls'
    /// state is for (checked under the lock they are stored under). True when they were taken.
    fn calls_take_contacts(self: &Shared, stamp: &Stamp, contacts: Vec<CallContact>) -> bool {
        if !self.calls_current(stamp) {
            return false;
        }
        let mut rt = self.calls.locked();
        if rt.identity.as_ref() != Some(stamp) {
            return false;
        }
        rt.contacts = contacts;
        rt.contacts_read = Some(Instant::now());
        rt.contacts_known = true;
        true
    }

    fn calls_publish(&self, change: impl FnOnce(&mut CallsRuntime)) {
        let status = {
            let mut rt = self.calls.locked();
            change(&mut rt);
            crate::state::CallsStatus {
                link: rt.link.clone(),
                contacts: rt.contacts.clone(),
                contacts_known: rt.contacts_known,
                call: rt.call.as_ref().map(|c| CallView {
                    number: c.number,
                    name: c.name.clone(),
                    phase: c.phase,
                    connecting_again: c.lost,
                    incoming: c.incoming,
                    connected_at_ms: c.connected_at,
                    muted: c.muted,
                    mic_level: c.levels.0,
                    remote_level: c.levels.1,
                }),
                menu_open: rt.menu_open,
                picked: rt.picked,
            }
        };
        self.update_if(|s| s.n4n0.calls.set(status));
        self.calls_ring();
    }

    /// The ring follows the call's phase: it starts when the phase asks for one and stops as soon as it does not.
    fn calls_ring(&self) {
        let (number, ring) = {
            let mut rt = self.calls.locked();
            let Some(c) = rt.call.as_mut() else { return };
            let ring = c.rings();
            if c.ring == ring {
                return;
            }
            c.ring = ring;
            c.ringing = None;
            let Some(ring) = ring else { return };
            (c.number, ring)
        };
        let snap = self.view();
        let quiet = Quiet {
            windows: ring == Ring::Called && super::notify_sounds::windows_quiet(),
            vrchat_busy: snap.launcher.me.as_ref().is_some_and(|me| me.status == orbiters_core::launcher::Status::Busy),
        };
        let volume = ring_volume(ring, &snap.settings.n4n0, quiet);
        drop(snap);
        let Some(volume) = volume.filter(|_| !cfg!(test)) else { return };
        // Answered or over meanwhile: nothing rings.
        if let Some(c) = self.calls.locked().current(number).filter(|c| c.ring == Some(ring)) {
            c.ringing = Some(Ringing::start(ring, volume, None));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The server of these tests, chosen for good. Until something chooses, it is Unity's switch on this computer; a test that
    /// draws the app beside these chooses production, and an account looked at before then was another server's.
    fn one_server() -> orbiters_core::account::Server {
        crate::controller::follow_environment(false);
        orbiters_core::account::Server::current()
    }

    /// Batch 1237: our call rings until it is answered, a friend's until it is taken, and nothing rings after.
    #[test]
    fn a_call_rings_only_while_it_waits_for_an_answer() {
        let now = Instant::now();
        let mut ours = Call::new(1, "c_1".into(), "Nova".into(), false, now);
        let mut theirs = Call::new(2, "c_1".into(), "Nova".into(), true, now);
        assert_eq!((ours.rings(), theirs.rings()), (Some(Ring::Calling), Some(Ring::Called)));
        for phase in [CallPhase::Connecting, CallPhase::Connected] {
            (ours.phase, theirs.phase) = (phase, phase);
            assert_eq!((ours.rings(), theirs.rings()), (None, None), "{phase:?}");
        }
    }

    #[test]
    fn rings_follow_their_setting_and_do_not_disturb() {
        let on = N4n0Settings::default();
        assert!(on.call_ring);
        for quiet in [Quiet { windows: true, vrchat_busy: false }, Quiet { windows: false, vrchat_busy: true }] {
            assert_eq!(ring_volume(Ring::Called, &on, quiet), None);
            assert_eq!(ring_volume(Ring::Calling, &on, quiet), Some(on.call_ring_volume), "the person's own call");
        }
        assert_eq!(ring_volume(Ring::Called, &on, Quiet::default()), Some(on.call_ring_volume));
        for off in [N4n0Settings { call_ring: false, ..on.clone() }, N4n0Settings { call_ring_volume: 0.0, ..on.clone() }] {
            assert_eq!(ring_volume(Ring::Called, &off, Quiet::default()), None);
            assert_eq!(ring_volume(Ring::Calling, &off, Quiet::default()), None);
        }
    }

    #[test]
    fn presence_change_wakes_cannot_skip_retry_after_and_the_latest_value_wins() {
        let start = Instant::now();
        let mut rt = CallsRuntime::default();
        assert_eq!(rt.presence_wait(start, true), Duration::ZERO);
        rt.presence_failed(start, retry_delay(429, Some("75")));
        for s in 1..75 {
            rt.friends_digest = s;
            assert_eq!(rt.presence_wait(start + Duration::from_secs(s), s % 2 == 0), Duration::from_secs(75 - s));
        }
        let now = start + Duration::from_secs(75);
        assert!(rt.presence_wait(now, false).is_zero());
        rt.presence_sent = Some(now);
        rt.presence_retry_at = None;
        rt.available_sent = Some(false);
        rt.friends_sent = Some(rt.friends_digest);
        assert_eq!(rt.presence_wait(now, false), PRESENCE_EVERY);
        assert_eq!(rt.presence_wait(now, true), PRESENCE_CHANGE);
        assert_eq!(retry_delay(429, None), PRESENCE_EVERY);
        assert_eq!(retry_delay(503, Some("1")), PRESENCE_EVERY);
    }

    /// Verifier (PRIV-7/CORE2-3): switching accounts during a call ends it here at once and sends nothing for it through
    /// the new account's signals (its hang-up goes to the old server, with the old credential).
    #[test]
    fn an_account_switch_ends_the_call_without_the_new_accounts_signals() {
        let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        let (tx, rx) = mpsc::channel();
        {
            let mut rt = ctl.calls.lock().unwrap();
            rt.signals = Some(tx);
            rt.identity = Some(("http://127.0.0.1:1/".into(), "old-credential".into()));
            let number = rt.dial("c_1", "Kite", Instant::now()).unwrap();
            let _ = rt.created(number, Ok("call-1".into()));
            while rx.try_recv().is_ok() {}
        }
        ctl.calls_follow_identity(&Api::at("http://127.0.0.1:2/"), "new-credential");
        assert!(ctl.calls.lock().unwrap().call.is_none(), "ended here");
        assert!(rx.try_recv().is_err(), "nothing for the old call goes through the new account's signals");
        assert_eq!(ctl.calls.lock().unwrap().identity.as_ref().map(|i| i.1.as_str()), Some("new-credential"));
    }

    /// CORE2-11: "link your VRChat account" and "busy" are Orbiters' own refusals (their code), not any 403 or 409 of
    /// something in front of it; a server from before codes still reads as before.
    #[test]
    fn refusals_are_read_by_their_code() {
        let e = |status: u16, code: Option<&str>| anyhow::Error::from(ApiError { status, message: String::new(), code: code.map(str::to_string) });
        assert!(not_linked(&e(403, Some("not_linked"))) && not_linked(&e(403, None)));
        assert!(!not_linked(&e(403, Some("feature_disabled"))), "another 403 is not about the link");
        assert!(!not_linked(&e(401, None)) && !not_linked(&anyhow::anyhow!("offline")));
        assert!(refused_as(&e(409, Some("busy")), 409, "busy") && refused_as(&e(409, None), 409, "busy"));
        assert!(!refused_as(&e(409, Some("conflict")), 409, "busy"));
    }

    /// A controller signed in as account 42 (in memory only: no account file is read and nothing goes to a server, as the
    /// account was never read for a server), whose session check said `allowed` of its N4N0 calls.
    fn signed_in_controller(allowed: bool) -> crate::controller::Shared {
        let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        ctl.account_runtime.lock().unwrap().account =
            Some(orbiters_core::account::Account { token: "orbit-test".into(), user: Some("42".into()), username: Some("Nova".into()), avatar_url: None, features: None });
        ctl.update(|s| s.account.state = crate::state::AccountState::SignedIn { username: "Nova".into() });
        let features = std::collections::BTreeMap::from([(orbiters_core::features::N4N0_CALLS.to_string(), allowed)]);
        ctl.calls_access_checked(one_server(), Some("42"), "orbit-test", Some(&features));
        ctl
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_calls_find_the_vrchat_sign_in_without_a_game() {
        let ctl = signed_in_controller(true);
        assert!(ctl.calls_local().account.is_none());
        let id = "usr_00000000-0000-0000-0000-000000000001";
        ctl.update(|s| {
            s.vrchat_login.allowed = true;
            s.vrchat_login.user = Some(orbiters_core::vrchat_api::User { id: id.into(), ..Default::default() });
        });
        let friend = "usr_00000000-0000-0000-0000-000000000002";
        ctl.update(|s| {
            s.launcher.source = orbiters_core::launcher::Source::SignedIn { user_id: id.into(), name: "Nova".into() };
            s.launcher.friends = vec![orbiters_core::launcher::Friend { id: friend.into(), ..Default::default() }];
        });
        let local = ctl.calls_local();
        assert_eq!(local.account.unwrap().0, id);
        assert!(local.friends.contains(friend));
        ctl.update(|s| {
            s.vrchat_login.user = None;
            s.vrchat.runs = vec![crate::state::VrchatRunShown { pid: 7, account_id: Some(friend.into()), ..Default::default() }];
        });
        assert!(ctl.calls_local().account.is_none());
        ctl.update(|s| s.launcher.desktop_game = Some(7));
        let local = ctl.calls_local();
        assert_eq!(local.account.unwrap(), (friend.into(), vrchat_accounts::Source::VrchatLog));
        assert!(local.friends.is_empty());
        ctl.update(|s| s.vrchat.runs[0].signed_out = true);
        assert!(ctl.calls_local().account.is_none());
    }

    /// Batch 1129 H: Orbiters says on the stream that something was shared with the member: what is shared is read at once
    /// (controller/shared_inbox.rs), whatever calls are; an event of another credential reaches nobody.
    #[test]
    fn a_share_said_on_the_stream_is_read_at_once_for_the_account_signed_in() {
        let ctl = signed_in_controller(false);
        let rest = ctl.rest("shared-inbox", |s| crate::controller::rest::Part::of(&s.account));
        ctl.on_call_event("capture_shared", json!({ "v": 1, "type": "capture", "id": 12, "grant": 41 }), "orbit-someone-else");
        assert!(!rest.wait(Some(Duration::ZERO)), "another credential's event");
        ctl.on_call_event("capture_shared", json!({ "v": 1, "type": "capture", "id": 12, "grant": 41 }), "orbit-test");
        assert!(rest.wait(Some(Duration::ZERO)), "read at once, with calls off for this account");
        assert!(ctl.view().n4n0.calls.call.is_none(), "it is no call");
    }

    /// A friend's call rings, as the server's stream brings it (with a relay, so an answer goes to the worker at once).
    fn ring(ctl: &crate::controller::Shared, id: &str) {
        ctl.on_call_event("incoming", ringing(id), "orbit-test");
    }

    fn ringing(id: &str) -> Value {
        json!({ "call": id, "from": { "id": "c_9", "name": "Kite" }, "offer": "v=0", "ice_servers": [{ "urls": "turn:relay.example.invalid" }] })
    }

    /// Request15 10: every way into a call asks `Controller::calls_open` (`controller/calls_access.rs`). Without N4N0 calls none starts anything (calling
    /// a friend from the window, the overlay or a menu, being rung, answering, the avatar's Call menu, pick and go), and
    /// Call is published as "Coming soon"; with them each does what it did before.
    #[test]
    fn every_way_into_a_call_is_closed_without_the_feature_and_open_with_it() {
        for allowed in [false, true] {
            let ctl = signed_in_controller(allowed);
            assert_eq!(ctl.calls_open(), allowed);
            let friends = vec![crate::state::CallContact { id: "c_1".into(), name: "Ada".into() }, crate::state::CallContact { id: "c_2".into(), name: "Ben".into() }];
            ctl.calls.lock().unwrap().contacts = friends;
            // Calling a friend (the window's N4N0 page, the overlay's and the avatar's menus all end here).
            ctl.call_contact("c_1".into());
            assert_eq!(ctl.calls.lock().unwrap().numbered, u64::from(allowed), "a call was dialled: {allowed}");
            ctl.calls.lock().unwrap().call = None;
            // The avatar's Call menu, its pick and its go.
            ctl.calls_menu();
            assert_eq!(ctl.calls.lock().unwrap().menu_open, allowed, "the Call menu: {allowed}");
            ctl.calls_pick(1.0);
            assert_eq!(ctl.calls.lock().unwrap().picked, if allowed { 1 } else { 0 }, "pick: {allowed}");
            ctl.calls.lock().unwrap().menu_open = false;
            // Being rung.
            ring(&ctl, "k_1");
            assert_eq!(ctl.call_ringing_in(), allowed, "rung: {allowed}");
            // Answering by the avatar's Call/Go, then by Answer (a press, or touching N4N0, which sends Answer): each on a
            // call that rings (without the feature, one put there as if it had rung). The call worker is not beside the test program: it is asked for, and the call ends.
            let rung_anyway = |ctl: &crate::controller::Shared, id: &str| {
                if allowed {
                    ring(ctl, id);
                } else {
                    let mut rt = ctl.calls.lock().unwrap();
                    let _ = rt.server_event("incoming", &ringing(id), Instant::now());
                }
            };
            ctl.calls.lock().unwrap().call = None;
            rung_anyway(&ctl, "k_2");
            let workers = ctl.calls.lock().unwrap().workers;
            assert_eq!(ctl.calls_go(), allowed, "Call/Go answers: {allowed}");
            assert_eq!(ctl.calls.lock().unwrap().workers > workers, allowed, "Call/Go asked the worker to answer: {allowed}");
            ctl.calls.lock().unwrap().call = None;
            rung_anyway(&ctl, "k_3");
            let workers = ctl.calls.lock().unwrap().workers;
            let number = ctl.calls.lock().unwrap().call.as_ref().unwrap().number;
            ctl.call_answer(number + 1);
            assert_eq!(ctl.calls.lock().unwrap().workers, workers, "another call's Answer");
            ctl.call_answer(number);
            assert_eq!(ctl.calls.lock().unwrap().workers > workers, allowed, "Answer asked the worker to answer: {allowed}");
            // What every surface reads: "Coming soon" without the feature.
            ctl.calls.lock().unwrap().call = None;
            ctl.calls_tick();
            let link = ctl.snapshot.lock().unwrap().n4n0.calls.link.clone();
            assert_eq!(link == crate::state::CallLink::ComingSoon, !allowed, "{link:?}");
            assert!(ctl.snapshot.lock().unwrap().n4n0.calls.call.is_none() || allowed, "no call to show, so no \"Talk with N4N0?\" either");
        }
    }

    /// Verify A2: an answer or a refusal comes back for the credential it was asked with. After another account signed in
    /// (account switch while it was on its way), it never opens nor closes the new account's calls.
    #[test]
    fn answers_for_the_account_before_a_switch_never_touch_the_next_one() {
        let server = one_server();
        let yes = std::collections::BTreeMap::from([(orbiters_core::features::N4N0_CALLS.to_string(), true)]);
        let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        let sign_in = |user: &str, token: &str| {
            ctl.account_runtime.lock().unwrap().account =
                Some(orbiters_core::account::Account { token: token.into(), user: Some(user.into()), username: Some(user.into()), avatar_url: None, features: None });
        };
        ctl.update(|s| s.account.state = crate::state::AccountState::SignedIn { username: "B".into() });
        // B signed in, without calls; A's yes (asked before the switch) arrives: B stays closed.
        sign_in("2", "orbit-b");
        ctl.calls_access_checked(server, Some("1"), "orbit-a", Some(&yes));
        assert!(!ctl.calls_open(), "A's yes is not B's");
        // B has calls; A's refusal arrives late: B stays open.
        ctl.calls_access_checked(server, Some("2"), "orbit-b", Some(&yes));
        assert!(ctl.calls_open());
        assert!(!ctl.calls_access_denied("orbit-a"), "A's refusal is not B's");
        assert!(ctl.calls_open());
        // B's own refusal closes B, and clears what was shown.
        ctl.calls.lock().unwrap().contacts = vec![crate::state::CallContact { id: "c_1".into(), name: "Ada".into() }];
        assert!(ctl.calls_access_denied("orbit-b"));
        assert!(!ctl.calls_open());
        assert!(ctl.calls.lock().unwrap().contacts.is_empty());
        assert_eq!(ctl.snapshot.lock().unwrap().n4n0.calls.link, crate::state::CallLink::ComingSoon);
        // An account without an id: told apart by its credential, never sharing another's answer.
        ctl.account_runtime.lock().unwrap().account =
            Some(orbiters_core::account::Account { token: "orbit-c".into(), user: None, username: Some("".into()), avatar_url: None, features: None });
        assert!(!ctl.calls_open());
        ctl.calls_access_checked(server, None, "orbit-d", Some(&yes));
        assert!(!ctl.calls_open(), "another credential without an id is another identity");
    }

    /// Verify A, should-fix: Orbiters closing calls (`calls_closed` on the stream of this credential) closes them here at
    /// once, with the friends to call and N4N0's call menu; one for another credential does nothing.
    #[test]
    fn calls_closed_on_the_stream_closes_calls_for_that_credential_only() {
        let ctl = signed_in_controller(true);
        ctl.calls.lock().unwrap().contacts = contacts(2);
        ctl.calls.lock().unwrap().menu_open = true;
        ctl.on_call_event("calls_closed", json!({ "code": "not_enabled" }), "orbit-someone-else");
        assert!(ctl.calls_open(), "another credential's stream");
        ring(&ctl, "k_1");
        assert!(ctl.call_ringing_in());
        ctl.on_call_event("calls_closed", json!({ "code": "not_enabled" }), "orbit-test");
        assert!(!ctl.calls_open());
        let rt = ctl.calls.lock().unwrap();
        assert!(rt.contacts.is_empty() && !rt.menu_open && rt.call.is_none(), "nothing of calls is left");
    }

    /// Verify2 blocker 3: an account switch while requests, events and signals of the account before are on their way.
    /// Its signal was stamped with its identity when made (and is dropped when dequeued under another), its contacts
    /// reply and its stream's events reach nobody, the calls' state follows the new account at once (what was read for
    /// the account before, friends, and N4N0's call menu go), and the new account's own data is taken.
    #[test]
    fn an_account_switch_drops_what_was_on_its_way_for_the_account_before() {
        let server = one_server();
        let base = Api::new(server).url("");
        let a: Stamp = (base.clone(), "orbit-test".into());
        let b: Stamp = (base, "orbit-b".into());
        let ctl = signed_in_controller(true);
        ctl.account_runtime.lock().unwrap().read = Some((server, None));
        ctl.calls.lock().unwrap().identity = Some(a.clone());
        // A signal made for A: queued with A's stamp.
        let (tx, rx) = mpsc::channel();
        {
            let mut rt = ctl.calls.lock().unwrap();
            rt.signals = Some(tx);
            ctl.calls_signal(&mut rt, Signal::Close { id: "k_1".into(), decline: false });
        }
        assert_eq!(rx.try_recv().unwrap().0, a);
        {
            let mut rt = ctl.calls.lock().unwrap();
            rt.local_read = Some(Instant::now());
            rt.friend_hashes = vec!["a-friend".into()];
            rt.menu_open = true;
            rt.contacts = contacts(1);
            rt.contacts_known = true;
        }
        // B signs in (with calls).
        ctl.account_runtime.lock().unwrap().account =
            Some(orbiters_core::account::Account { token: "orbit-b".into(), user: Some("43".into()), username: Some("B".into()), avatar_url: None, features: None });
        let yes = std::collections::BTreeMap::from([(orbiters_core::features::N4N0_CALLS.to_string(), true)]);
        ctl.calls_access_checked(server, Some("43"), "orbit-b", Some(&yes));
        assert!(!ctl.calls_current(&a) && ctl.calls_current(&b), "A's queued signal is dropped when dequeued");
        // Before the calls' state followed: A's contacts reply and A's stream event reach nobody.
        assert!(!ctl.calls_take_contacts(&a, contacts(3)));
        ctl.on_call_event("incoming", ringing("k_9"), "orbit-test");
        assert!(!ctl.call_ringing_in(), "A's ring never reaches B");
        // The switch is followed at once: nothing read for A is kept for B.
        ctl.calls_account_changed();
        {
            let rt = ctl.calls.lock().unwrap();
            assert_eq!(rt.identity.as_ref(), Some(&b));
            assert!(rt.local_read.is_none() && rt.friend_hashes.is_empty(), "this computer's VRChat friends are read again for B");
            assert!(rt.contacts.is_empty() && !rt.menu_open);
            // Who can be called is not known for B (Call stays as it is, never greyed on A's answer: Enzo, 2026-12-04).
            assert!(!rt.contacts_known);
        }
        // A's late refusal leaves B's state alone; B's own data is taken.
        assert!(ctl.calls_take_contacts(&b, contacts(2)));
        assert!(!ctl.calls_access_denied("orbit-test"));
        assert_eq!(ctl.calls.lock().unwrap().contacts.len(), 2);
        assert!(ctl.calls.lock().unwrap().contacts_known, "B's answer: known");
        ring(&ctl, "k_10");
        ctl.on_call_event("incoming", ringing("k_10"), "orbit-b");
        assert!(ctl.call_ringing_in(), "B's own ring");
    }

    /// Verify3 blocker 2: an explicit sign-out, then a sign-in as B. Nothing read or shown for A survives the sign-out
    /// (this computer's VRChat account A's link screen named, friend hashes, the read's time, friends to call, N4N0's call
    /// menu), and B's first look starts from nothing.
    #[test]
    fn a_sign_out_then_a_sign_in_as_b_keeps_nothing_of_a() {
        let server = one_server();
        let ctl = signed_in_controller(true);
        ctl.account_runtime.lock().unwrap().read = Some((server, None));
        let a: Stamp = (Api::new(server).url(""), "orbit-test".into());
        {
            let mut rt = ctl.calls.lock().unwrap();
            rt.identity = Some(a);
            rt.local = LocalVrchat { account: Some(("usr_a".into(), vrchat_accounts::Source::Vrcx)), ..Default::default() };
            rt.local_read = Some(Instant::now());
            rt.friend_hashes = vec!["a-friend".into()];
            rt.friends_digest = 7;
            rt.contacts = contacts(2);
            rt.menu_open = true;
            rt.link = CallLink::NotLinked { account: "usr_a".into(), source: "VRCX".into() };
        }
        ctl.calls_publish(|_| {});
        ctl.leave_unless_same(None);
        {
            let rt = ctl.calls.lock().unwrap();
            assert!(rt.identity.is_none());
            assert!(rt.local.account.is_none() && rt.local_read.is_none() && rt.friend_hashes.is_empty() && rt.friends_digest == 0, "A's VRChat read goes");
            assert!(rt.contacts.is_empty() && !rt.menu_open);
        }
        let shown = ctl.snapshot.lock().unwrap().n4n0.calls.clone();
        assert!(!matches!(shown.link, CallLink::NotLinked { .. }) && shown.contacts.is_empty(), "published at once: {:?}", shown.link);
        // B signs in: from nobody, the state follows B and still holds nothing of A.
        ctl.account_runtime.lock().unwrap().account =
            Some(orbiters_core::account::Account { token: "orbit-b".into(), user: Some("43".into()), username: Some("B".into()), avatar_url: None, features: None });
        ctl.calls.lock().unwrap().local_read = Some(Instant::now());
        ctl.calls_account_changed();
        let rt = ctl.calls.lock().unwrap();
        assert_eq!(rt.identity.as_ref().map(|i| i.1.as_str()), Some("orbit-b"));
        assert!(rt.local_read.is_none(), "B's first presence reads this computer's VRChat account again");
    }

    /// Verify4: a connected call at sign-out ends here at once, on the signing-out thread: the call goes, its media worker
    /// stops, its signals' queue goes, and the published state no longer names the friend. B, signing in next, sees
    /// nothing of it and has nothing of it to hang up.
    #[test]
    fn a_connected_call_ends_here_at_sign_out_and_nothing_of_it_reaches_b() {
        let server = one_server();
        let ctl = signed_in_controller(true);
        ctl.account_runtime.lock().unwrap().read = Some((server, None));
        let (tx, rx) = mpsc::channel();
        {
            let mut rt = ctl.calls.lock().unwrap();
            // The identity the call was made under (a server address nothing listens on: its end goes nowhere).
            rt.identity = Some(("http://127.0.0.1:1/".into(), "orbit-test".into()));
            rt.signals = Some(tx);
            let mut call = Call::new(1, "c_1".into(), "Kite".into(), false, Instant::now());
            call.id = Some("k_a".into());
            call.phase = CallPhase::Connected;
            call.connected_at = Some(1);
            call.open = true;
            rt.call = Some(call);
            rt.numbered = 1;
            // A stand-in for the call worker: a process reading its commands until it is told to quit or is ended.
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                let mut child = Command::new("cmd").args(["/C", "more"]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(0x0800_0000).spawn().unwrap();
                let stdin = child.stdin.take().unwrap();
                rt.worker = Some(Worker { child, stdin, number: 1, ended: false });
            }
        }
        ctl.calls_publish(|_| {});
        assert_eq!(ctl.snapshot.lock().unwrap().n4n0.calls.call.as_ref().map(|c| c.name.as_str()), Some("Kite"));
        let started = Instant::now();
        ctl.leave_unless_same(None);
        assert!(started.elapsed() < Duration::from_secs(3), "at once, not after the calls' thread or a request");
        {
            let rt = ctl.calls.lock().unwrap();
            assert!(rt.call.is_none(), "the call ended here");
            assert!(rt.worker.is_none(), "its media worker stopped");
            assert!(rt.signals.is_none(), "its queued signals went");
        }
        assert!(ctl.snapshot.lock().unwrap().n4n0.calls.call.is_none(), "nobody's name is shown any more");
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err(), "nothing of it goes through the queue");
        // B signs in: nothing of A's call to see or hang up.
        ctl.account_runtime.lock().unwrap().account =
            Some(orbiters_core::account::Account { token: "orbit-b".into(), user: Some("43".into()), username: Some("B".into()), avatar_url: None, features: None });
        ctl.calls_account_changed();
        ctl.call_end(1);
        let rt = ctl.calls.lock().unwrap();
        assert!(rt.call.is_none() && rt.identity.as_ref().is_some_and(|i| i.1 == "orbit-b"));
        assert!(rt.signals.is_none(), "B's Hang up had nothing of A's call to send");
    }

    /// A's account signed in on production, in a connected call with Kite (set up here, not with a server: no id yet,
    /// so leaving tells no server anything), its calls' state stamped as the account's own.
    fn signed_in_as_a_in_a_call() -> crate::controller::Shared {
        let server = orbiters_core::account::Server::Production;
        let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        {
            let mut rt = ctl.account_runtime.lock().unwrap();
            rt.read = Some((server, None));
            rt.account = Some(orbiters_core::account::Account { token: "orbit-a".into(), user: Some("1".into()), username: Some("A".into()), avatar_url: None, features: None });
        }
        ctl.update(|s| s.account.state = crate::state::AccountState::SignedIn { username: "A".into() });
        {
            let mut rt = ctl.calls.lock().unwrap();
            rt.identity = Some((Api::new(server).url(""), "orbit-a".into()));
            let mut call = Call::new(1, "c_1".into(), "Kite".into(), false, Instant::now());
            call.phase = CallPhase::Connected;
            call.connected_at = Some(1);
            rt.call = Some(call);
            rt.numbered = 1;
        }
        ctl.calls_publish(|_| {});
        ctl
    }

    /// Verify4-r21 P2, verify5-r21 M1, through the real commands: Hang up and Mute end and mute the call their button showed,
    /// whoever Orbiters takes the person for by then; for another call, or the one of a member who left, they do nothing.
    #[test]
    fn a_hang_up_is_for_the_call_it_showed() {
        use crate::ipc::N4n0Command;
        let server = orbiters_core::account::Server::Production;
        let ctl = signed_in_as_a_in_a_call();
        ctl.sign_in_for_test("1");
        let shown = ctl.snapshot.lock().unwrap().n4n0.calls.call.as_ref().map(|c| c.number).unwrap();
        let at = |epoch: u64| Some(orbiters_n4n0::Stamp { epoch, question: None, surface: orbiters_n4n0::Surface::Window, seq: orbiters_n4n0::next_input() });
        let a = ctl.identity_epoch();
        // Where nothing must come of a press, a moment for it to come; else the state itself (the clock only against a hang).
        let settle = || std::thread::sleep(Duration::from_millis(100));
        let muted = || ctl.calls.lock().unwrap().call.as_ref().map(|c| c.muted);
        let comes = |want: Option<bool>, what: &str| {
            let since = Instant::now();
            while muted() != want {
                assert!(since.elapsed() < Duration::from_secs(20), "{what}: {:?}", muted());
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        for (call, stamp) in [(Some(shown + 1), at(a)), (None, at(a)), (Some(shown), None)] {
            ctl.n4n0_command(N4n0Command::MuteCall { on: true, call, stamp });
            ctl.n4n0_command(N4n0Command::EndCall { call, stamp });
        }
        settle();
        assert_eq!(muted(), Some(false), "for another call, for none, or by nobody's press");
        // The account's file cannot be read: nobody is known, the call goes on, and is muted and left all the same, by what a
        // window showed before or since.
        ctl.account_runtime.lock().unwrap().read = Some((server, None));
        ctl.read_account_with(server, None, false, || Err(anyhow::anyhow!("being written")), |_| unreachable!());
        assert_eq!(ctl.signed_as(), orbiters_n4n0::status::SignedAs::Unknown);
        ctl.n4n0_command(N4n0Command::MuteCall { on: true, call: Some(shown), stamp: at(ctl.identity_epoch()) });
        comes(Some(true), "muted");
        ctl.n4n0_command(N4n0Command::MuteCall { on: false, call: Some(shown), stamp: at(a) });
        comes(Some(false), "heard again");
        let late = at(a);
        ctl.n4n0_command(N4n0Command::EndCall { call: Some(shown), stamp: at(ctl.identity_epoch()) });
        comes(None, "left");
        // Another call since: a press that comes late is not for it.
        {
            let mut rt = ctl.calls.lock().unwrap();
            rt.numbered += 1;
            let mut call = Call::new(rt.numbered, "c_2".into(), "Nova".into(), false, Instant::now());
            call.phase = CallPhase::Connected;
            rt.call = Some(call);
        }
        ctl.n4n0_command(N4n0Command::MuteCall { on: true, call: Some(shown), stamp: at(ctl.identity_epoch()) });
        ctl.n4n0_command(N4n0Command::EndCall { call: Some(shown), stamp: late });
        settle();
        assert_eq!(muted(), Some(false));
    }

    fn in_a_call(ctl: &crate::controller::Shared) -> bool {
        ctl.calls.lock().unwrap().call.is_some() && ctl.snapshot.lock().unwrap().n4n0.calls.call.is_some()
    }

    /// Verify5 blocker: every path that changes the signed-in identity leaves BEFORE the next identity is installed: when
    /// the account left, the credential still installed was A's, A's call (and its media) and A's friend's share offer
    /// were gone, and Orbiters' check of B had not been asked yet. Paths that change nothing leave nothing.
    #[test]
    fn every_identity_change_leaves_before_the_next_identity_is_installed() {
        use orbiters_core::account::{Account, Server};
        let b = || Account { token: "orbit-b".into(), user: Some("2".into()), username: Some("B".into()), avatar_url: None, features: None };
        let a_again = || Account { token: "orbit-a".into(), user: Some("1".into()), username: Some("A".into()), avatar_url: None, features: None };
        // What each path does to a controller signed in as A, in a call, with a friend's offer on screen.
        type Path = fn(&crate::controller::Shared, &dyn Fn() -> Account, &dyn Fn() -> Account);
        let paths: Vec<(&str, Path, bool)> = vec![
            ("another tool signs in as B (same server)", |ctl, b, _| reread(ctl, Server::Production, Ok(Some(b()))), true),
            ("environment switch to a server with B saved", |ctl, b, _| reread(ctl, Server::Development, Ok(Some(b()))), true),
            ("environment switch to a server with nobody saved", |ctl, _, _| reread(ctl, Server::Development, Ok(None)), true),
            ("another tool signs out (the file is gone)", |ctl, _, _| reread(ctl, Server::Production, Ok(None)), true),
            ("browser sign-in as B (the gate serve_sign_in calls before installing)", |ctl, b, _| {
                assert!(ctl.leave_unless_same(Some((Server::Production, b().token.as_str()))));
                ctl.account_runtime.lock().unwrap().account = Some(b());
            }, true),
            ("sign-out here, the file removed", |ctl, _, _| ctl.sign_out_with(Server::Production, || Ok(())).unwrap(), true),
            ("the same credential read again", |ctl, _, a| reread(ctl, Server::Production, Ok(Some(a()))), false),
            ("the file cannot be read for a moment", |ctl, _, _| reread(ctl, Server::Production, Err(anyhow::anyhow!("being written"))), false),
            ("sign-out whose removal failed", |ctl, _, _| assert!(ctl.sign_out_with(Server::Production, || Err(anyhow::anyhow!("denied"))).is_err()), false),
        ];
        fn reread(ctl: &crate::controller::Shared, server: Server, saved: anyhow::Result<Option<Account>>) {
            let checked = ctl.clone();
            ctl.read_account_with(server, None, false, move || saved, move |_| {
                // When Orbiters is asked about B, A has already left: nothing of A's call is held or shown.
                let rt = checked.calls.lock().unwrap();
                if rt.left_with.is_some() {
                    assert!(rt.call.is_none(), "A's call ended before B was checked");
                }
                drop(rt);
                Err(anyhow::anyhow!("offline in tests"))
            });
        }
        for (name, path, leaves) in paths {
            let ctl = signed_in_as_a_in_a_call();
            ctl.shared_offer_on_screen(&format!("{}\n{}", Api::new(Server::Production).url(""), "orbit-a"));
            assert!(ctl.snapshot.lock().unwrap().shared_view.offer.is_some());
            path(&ctl, &b, &a_again);
            let left_with = ctl.calls.lock().unwrap().left_with.clone();
            if leaves {
                assert_eq!(left_with, Some(Some("orbit-a".to_string())), "{name}: left while A was still installed");
                assert!(!in_a_call(&ctl), "{name}: A's call ended here");
                assert!(ctl.snapshot.lock().unwrap().shared_view.offer.is_none(), "{name}: A's friend's offer went");
            } else {
                assert_eq!(left_with, None, "{name}: nothing left");
                assert!(in_a_call(&ctl), "{name}: the call goes on");
            }
        }
    }

    /// Verify-r21 blocker 3: N4N0's conversation, its log and what it asks belong to the Orbiters member that had them.
    /// Another one (or nobody) installed: all of it goes as they are; the same one read again keeps it.
    #[test]
    fn the_next_orbiters_account_inherits_nothing_of_n4n0s_conversation() {
        use orbiters_core::account::{Account, Server};
        let ctl = signed_in_as_a_in_a_call();
        let said = |ctl: &crate::controller::Shared| {
            let s = ctl.snapshot.lock().unwrap();
            (s.n4n0.lines.len(), s.n4n0.assistant.log.len())
        };
        // As the account thread reads A's file.
        let a = ctl.account_runtime.lock().unwrap().account.clone().expect("A is signed in");
        let installs = |account: Option<Account>| {
            ctl.install_account(|rt| {
                rt.read = Some((Server::Production, None));
                rt.account = account;
            })
        };
        installs(Some(a.clone()));
        let stamp = orbiters_n4n0::Stamp { epoch: ctl.identity_epoch(), question: None, surface: orbiters_n4n0::Surface::Window, seq: orbiters_n4n0::next_input() };
        // A short command N4N0 does by itself (no server): a line of A's, an entry of A's log.
        ctl.n4n0_command(crate::ipc::N4n0Command::Ask { text: "turn on fast walk".into(), stamp: Some(stamp) });
        let (lines, log) = said(&ctl);
        assert!(lines > 0 && log > 0, "A said something ({lines} lines, {log} log entries)");
        assert!(!ctl.leave_unless_same(Some((Server::Production, a.token.as_str()))), "the same account read again");
        installs(Some(a));
        assert_eq!(said(&ctl), (lines, log), "kept for the same account");
        installs(Some(Account { token: "orbit-b".into(), user: Some("b".into()), username: Some("b".into()), avatar_url: None, features: None }));
        assert_eq!(said(&ctl), (0, 0), "nothing of A's conversation or log for B");
        assert!(ctl.snapshot.lock().unwrap().n4n0.confirmations.is_empty());
        // A sentence typed for A, arriving now: nothing of it is done.
        let late = orbiters_n4n0::Stamp { seq: orbiters_n4n0::next_input(), ..stamp };
        ctl.n4n0_command(crate::ipc::N4n0Command::Ask { text: "turn off fast walk".into(), stamp: Some(late) });
        assert_eq!(ctl.snapshot.lock().unwrap().n4n0.assistant.log.len(), 0);
    }

    /// Verify5 (2): a friend calling just before a sign-out: the toast naming them goes with the account, not at the end
    /// of its 4.2 seconds.
    #[test]
    fn a_callers_name_on_a_toast_goes_when_the_account_leaves() {
        let ctl = signed_in_controller(true);
        ctl.account_runtime.lock().unwrap().read = Some((one_server(), None));
        ctl.calls.lock().unwrap().identity = Some(("http://127.0.0.1:1/".into(), "orbit-test".into()));
        ring(&ctl, "k_1");
        let calling = |ctl: &crate::controller::Shared| {
            ctl.notices.lock().unwrap().iter().any(|n| matches!(n, crate::controller::Notice::Toast { message, .. } if message.contains("Kite")))
        };
        assert!(calling(&ctl), "the toast names the friend calling");
        assert!(ctl.leave_unless_same(None));
        assert!(!calling(&ctl), "gone with the account");
    }

    /// Verify5 (4): a media worker that stopped reading its commands (its pipe full) never stalls a departure: the leave
    /// returns at once and the worker is ended by its own handle.
    #[cfg(windows)]
    #[test]
    fn a_stuck_worker_never_stalls_a_departure() {
        use std::io::Write as _;
        use std::os::windows::io::AsHandle;
        use std::os::windows::process::CommandExt;
        let ctl = signed_in_as_a_in_a_call();
        // A process that never reads its standard input, and that input filled until a write would block.
        let mut child = Command::new("ping").args(["-n", "60", "127.0.0.1"]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(0x0800_0000).spawn().unwrap();
        let stdin = child.stdin.take().unwrap();
        let mut filler = std::fs::File::from(stdin.as_handle().try_clone_to_owned().unwrap());
        let (full_tx, full_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let chunk = vec![b'x'; 4096];
            loop {
                let _ = full_tx.send(());
                if filler.write_all(&chunk).is_err() {
                    let _ = full_tx.send(());
                    break;
                }
            }
        });
        // Until the filler blocks (no word from it for a moment).
        while full_rx.recv_timeout(Duration::from_millis(300)).is_ok() {}
        ctl.calls.lock().unwrap().worker = Some(Worker { child, stdin, number: 1, ended: false });
        let (done_tx, done_rx) = mpsc::channel();
        let leaving = ctl.clone();
        std::thread::spawn(move || {
            leaving.leave_unless_same(None);
            let _ = done_tx.send(());
        });
        assert!(done_rx.recv_timeout(Duration::from_secs(20)).is_ok(), "the departure did not wait on the worker");
        // Ended by its own handle: the filler's write fails once the process is gone.
        assert!(full_rx.recv_timeout(Duration::from_secs(20)).is_ok(), "the worker's process ended");
    }

    /// Verify5 (4): only a confirmed change of identity leaves. An account file that cannot be read for a moment, or a
    /// sign-out whose removal failed (the account stays signed in), leave a healthy call alone.
    #[test]
    fn a_transient_read_or_a_failed_sign_out_keeps_the_call() {
        let ctl = signed_in_as_a_in_a_call();
        ctl.read_account_from(orbiters_core::account::Server::Production, None, false, || Err(anyhow::anyhow!("being written")));
        assert!(in_a_call(&ctl), "an unreadable file is not a sign-out");
        assert_eq!(ctl.account_runtime.lock().unwrap().account.as_ref().map(|a| a.token.as_str()), Some("orbit-a"));
        assert!(ctl.sign_out_with(orbiters_core::account::Server::Production, || Err(anyhow::anyhow!("access denied"))).is_err());
        assert!(in_a_call(&ctl), "nothing was signed out");
    }

    /// Verify2 blocker 3: the cleanup of a refusal touches only the state of the credential refused, in the same change.
    #[test]
    fn a_refusal_clears_only_the_state_of_its_own_credential() {
        let ctl = signed_in_controller(true);
        {
            let mut rt = ctl.calls.lock().unwrap();
            rt.identity = Some(("http://127.0.0.1:1/".into(), "orbit-other".into()));
            rt.contacts = contacts(2);
            rt.menu_open = true;
        }
        assert!(ctl.calls_access_denied("orbit-test"), "this credential's calls close");
        let rt = ctl.calls.lock().unwrap();
        assert_eq!(rt.contacts.len(), 2, "the state held for another credential is not touched");
        assert!(rt.menu_open);
    }

    /// Batch 1302: calls switched on send nothing of the friends while their codes may not go.
    #[test]
    fn calls_stay_off_without_the_friends_codes() {
        let ctl = signed_in_controller(true);
        for (answer, off) in [(true, false), (false, true)] {
            ctl.update(|s| {
                (s.settings.n4n0.enabled, s.settings.n4n0.calls) = (true, true);
                s.settings.consent.friends = answer;
            });
            ctl.calls_tick();
            assert_eq!(ctl.snapshot.lock().unwrap().n4n0.calls.link == crate::state::CallLink::Off, off, "{answer:?}");
        }
    }

    /// Signed out, or the server's word not come yet: closed. A refusal of a call request closes calls at once.
    #[test]
    fn calls_close_when_signed_out_unknown_or_refused() {
        let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        assert!(!ctl.calls_open(), "nobody signed in");
        ctl.calls_tick();
        assert_eq!(ctl.snapshot.lock().unwrap().n4n0.calls.link, crate::state::CallLink::ComingSoon);
        let ctl = signed_in_controller(true);
        assert!(ctl.calls_access_denied("orbit-test"));
        assert!(!ctl.calls_open());
        // A session check from an older server says nothing of features: what was known stays.
        let ctl = signed_in_controller(true);
        ctl.calls_access_checked(one_server(), Some("42"), "orbit-test", None);
        assert!(ctl.calls_open());
    }

    /// Verify A3: a relay refusal is final, even for a direct call: no worker starts, the call ends, and it says why. A
    /// failure that is not a refusal still lets a direct call go on; calls closed meanwhile end it.
    #[test]
    fn a_relay_refusal_never_starts_a_worker() {
        let mut rt = CallsRuntime { direct: true, ..Default::default() };
        let number = rt.dial("c_1", "Ada", Instant::now()).unwrap();
        let acts = rt.dial_with_relays(number, Relays::Denied, true, true, None);
        assert!(acts.worker.is_empty(), "no offer: {:?}", acts.worker);
        assert!(rt.call.is_none());
        assert!(acts.notice.is_some_and(|(_, text)| text.contains("coming soon")));
        let number = rt.dial("c_1", "Ada", Instant::now()).unwrap();
        assert!(rt.dial_with_relays(number, Relays::Got(Vec::new()), false, true, None).worker.is_empty(), "closed meanwhile");
        let number = rt.dial("c_1", "Ada", Instant::now()).unwrap();
        let acts = rt.dial_with_relays(number, Relays::Failed("offline".into()), true, true, None);
        assert!(matches!(acts.worker.as_slice(), [CallCommand::Offer { .. }]), "a direct call without relays");
    }

    /// Verify A3: an answer that waited for the relays is for the call that was pressed. Another call ringing by then is
    /// not answered without its own press; a refusal declines the pressed one.
    #[test]
    fn a_delayed_answer_acts_only_on_the_call_pressed() {
        let now = Instant::now();
        let mut rt = CallsRuntime::default();
        let _ = incoming(&mut rt, "k_1", now);
        let pressed = rt.call.as_ref().unwrap().number;
        // That call ended while the relays were asked for, and another one rings now.
        let _ = rt.finish(Ending::Missed, false);
        let _ = incoming(&mut rt, "k_2", now);
        let acts = rt.answer_with_relays(pressed, Relays::Got(Vec::new()), true, None, now);
        assert!(acts.worker.is_empty() && rt.call.as_ref().is_some_and(Call::ringing_in), "k_2 still rings, unanswered");
        // The pressed call itself: answered; refused, declined.
        let k2 = rt.call.as_ref().unwrap().number;
        let refused = rt.answer_with_relays(k2, Relays::Denied, true, None, now);
        assert!(refused.worker.is_empty() && rt.call.is_none());
        assert!(matches!(refused.signals.as_slice(), [Signal::Close { decline: true, .. }]));
        let _ = incoming(&mut rt, "k_3", now);
        let k3 = rt.call.as_ref().unwrap().number;
        assert!(rt.answer_with_relays(k3, Relays::Got(Vec::new()), false, None, now).worker.is_empty(), "closed meanwhile: declined");
        let _ = incoming(&mut rt, "k_4", now);
        let k4 = rt.call.as_ref().unwrap().number;
        assert!(matches!(rt.answer_with_relays(k4, Relays::Got(Vec::new()), true, None, now).worker.as_slice(), [CallCommand::Answer { .. }]));
    }

    fn contacts(n: usize) -> Vec<CallContact> {
        (0..n).map(|i| CallContact { id: format!("c_{i}"), name: format!("Friend {i}") }).collect()
    }

    #[test]
    fn the_menu_shows_four_contacts_around_the_chosen_one() {
        assert!(menu_text(&[], 0).starts_with("No friend"));
        let list = contacts(6);
        assert_eq!(menu_text(&list, 1), "  Friend 0\n> Friend 1\n  Friend 2\n  Friend 3");
        assert_eq!(menu_text(&list, 5), "  Friend 4\n> Friend 5");
        assert_eq!(menu_text(&list, 99), "  Friend 4\n> Friend 5", "past the end: the last");
    }

    #[test]
    fn the_radial_spreads_over_the_list() {
        assert_eq!(pick(0.0, 6), 0);
        assert_eq!(pick(0.5, 6), 3);
        assert_eq!(pick(1.0, 6), 5);
        assert_eq!(pick(0.7, 0), 0);
    }

    fn candidate(n: u32) -> IceCandidate {
        IceCandidate { candidate: format!("candidate:{n} 1 udp 1 203.0.113.{n} 9 typ relay raddr 0.0.0.0 rport 0"), ..Default::default() }
    }

    /// Our call to Friend, its worker command sent (worker 1).
    fn calling(rt: &mut CallsRuntime, now: Instant) -> u64 {
        let number = rt.dial("c_1", "Friend", now).unwrap();
        let offer = rt.offer(number, vec![], None).unwrap();
        assert!(matches!(offer, CallCommand::Offer { call, relay_only: true, .. } if call == number));
        rt.current(number).unwrap().worker = Some(1);
        number
    }

    fn incoming(rt: &mut CallsRuntime, id: &str, now: Instant) -> Acts {
        rt.server_event("incoming", &json!({ "call": id, "from": { "id": "c_9", "name": "Rexouium Fan" }, "offer": "v=0", "ice_servers": null }), now)
    }

    #[test]
    fn a_late_event_of_an_ended_call_never_acts_on_the_next() {
        let now = Instant::now();
        let mut rt = CallsRuntime::default();
        let a = calling(&mut rt, now);
        // Hung up before Orbiters gave the call its id: nothing to tell it yet.
        let acts = rt.hang_up();
        assert_eq!(acts.worker, vec![CallCommand::Hangup { call: a }]);
        assert!(acts.signals.is_empty());
        let b = calling(&mut rt, now);
        assert_ne!(a, b);
        // A's offer, candidates, connection and failure change nothing for B.
        for e in [
            CallEvent::Offer { call: a, sdp: "v=0".into() },
            CallEvent::Candidate { call: a, candidate: candidate(1) },
            CallEvent::Connected { call: a },
            CallEvent::Ended { call: a, reason: EndReason::Failed },
            CallEvent::Error { call: a, message: "late".into() },
        ] {
            let acts = rt.worker_event(e, now);
            assert!(acts.worker.is_empty() && acts.signals.is_empty() && acts.say.is_none() && acts.notice.is_none());
        }
        let c = rt.call.as_ref().unwrap();
        assert_eq!((c.number, c.phase, c.outbox.len()), (b, CallPhase::Calling, 0));
        // Orbiters' answer for A comes now: A is ended there too, so it stops ringing at the friend's.
        let acts = rt.created(a, Ok("k_a".into()));
        assert_eq!(acts.signals, vec![Signal::Close { id: "k_a".into(), decline: false }]);
        assert_eq!(rt.call.as_ref().unwrap().id, None, "B keeps waiting for its own id");
        // A worker that carried an older call ends: B goes on.
        rt.current(b).unwrap().worker = Some(2);
        assert!(rt.worker_exit(1).say.is_none());
        assert!(rt.call.is_some());
        let acts = rt.worker_exit(2);
        assert_eq!(acts.say.as_deref(), Some("The call with Friend could not connect."));
        assert!(rt.call.is_none());
    }

    #[test]
    fn the_caller_holds_its_candidates_until_the_friend_answers() {
        let now = Instant::now();
        let mut rt = CallsRuntime::default();
        let n = calling(&mut rt, now);
        let acts = rt.worker_event(CallEvent::Offer { call: n, sdp: "v=0".into() }, now);
        assert_eq!(acts.signals, vec![Signal::Create { number: n, contact: "c_1".into(), offer: "v=0".into() }]);
        for i in 1..=2 {
            assert!(rt.worker_event(CallEvent::Candidate { call: n, candidate: candidate(i) }, now).signals.is_empty());
        }
        rt.created(n, Ok("k_1".into()));
        // The call has its id but only rings: still nothing about this computer leaves.
        assert!(rt.worker_event(CallEvent::Candidate { call: n, candidate: candidate(3) }, now).signals.is_empty());
        let acts = rt.server_event("answered", &json!({ "call": "k_1", "answer": "v=0 answer" }), now);
        assert_eq!(acts.worker, vec![CallCommand::RemoteAnswer { call: n, sdp: "v=0 answer".into() }]);
        assert_eq!(acts.signals, vec![Signal::Candidates { id: "k_1".into(), round: 0, candidates: vec![candidate(1), candidate(2), candidate(3)] }]);
        assert_eq!(rt.call.as_ref().unwrap().phase, CallPhase::Connecting);
        // From now on they go as they come, and the friend's go to the worker.
        assert_eq!(
            rt.worker_event(CallEvent::Candidate { call: n, candidate: candidate(4) }, now).signals,
            vec![Signal::Candidates { id: "k_1".into(), round: 0, candidates: vec![candidate(4)] }]
        );
        let acts = rt.server_event("candidates", &json!({ "call": "k_1", "candidates": ["candidate:5 1 udp 1 198.51.100.5 9 typ relay"] }), now);
        assert!(matches!(&acts.worker[..], [CallCommand::Candidates { call, candidates }] if *call == n && candidates.len() == 1));
        let acts = rt.worker_event(CallEvent::Connected { call: n }, now);
        assert_eq!(acts.say.as_deref(), Some("On a call with Friend."));
        let acts = rt.server_event("ended", &json!({ "call": "k_1" }), now);
        assert_eq!(acts.say.as_deref(), Some("Call with Friend ended."));
        assert_eq!(acts.worker, vec![CallCommand::Hangup { call: n }]);
        assert!(acts.signals.is_empty(), "Orbiters told this side: nothing to tell it back");
    }

    #[test]
    fn the_callee_keeps_the_candidates_that_come_while_it_rings() {
        let now = Instant::now();
        let mut rt = CallsRuntime::default();
        let acts = incoming(&mut rt, "k_7", now);
        assert!(acts.publish, "the Answer button shows at once");
        assert_eq!(acts.say.as_deref(), Some("Rexouium Fan is calling. Touch me or press Call to answer."));
        // The caller's candidates (an older desktop sends them at once) wait for the answer.
        let acts = rt.server_event(
            "candidates",
            &json!({ "call": "k_7", "candidates": [{ "candidate": "candidate:1 1 udp 1 203.0.113.1 9 typ srflx", "sdpMid": "0" }] }),
            now,
        );
        assert!(acts.worker.is_empty());
        rt.mute(true);
        let acts = rt.answer(Some("mic-1".into()), now);
        let number = rt.call.as_ref().unwrap().number;
        assert_eq!(acts.worker.len(), 2);
        assert!(matches!(&acts.worker[0], CallCommand::Answer { call, offer, ice_servers, mic, muted: true, relay_only: true }
            if *call == number && offer == "v=0" && ice_servers.is_empty() && mic.as_deref() == Some("mic-1")));
        assert!(matches!(&acts.worker[1], CallCommand::Candidates { candidates, .. } if candidates.len() == 1));
        rt.current(number).unwrap().worker = Some(1);
        // This side's candidates wait for its own answer to go first.
        assert!(rt.worker_event(CallEvent::Candidate { call: number, candidate: candidate(2) }, now).signals.is_empty());
        let acts = rt.worker_event(CallEvent::Answer { call: number, sdp: "v=0 answer".into() }, now);
        assert_eq!(
            acts.signals,
            vec![
                Signal::Answer { number, id: "k_7".into(), sdp: "v=0 answer".into() },
                Signal::Candidates { id: "k_7".into(), round: 0, candidates: vec![candidate(2)] }
            ]
        );
    }

    #[test]
    fn events_about_another_call_are_ignored_and_a_second_call_is_declined() {
        let now = Instant::now();
        let mut rt = CallsRuntime::default();
        incoming(&mut rt, "k_1", now);
        for event in ["declined", "ended", "answered", "candidates"] {
            let acts = rt.server_event(event, &json!({ "call": "k_2", "candidates": ["candidate:1"], "answer": "x" }), now);
            assert!(acts.worker.is_empty() && acts.signals.is_empty() && acts.say.is_none(), "{event}");
        }
        assert!(rt.call.as_ref().is_some_and(Call::ringing_in));
        // Another friend calls meanwhile: declined for them; the same call again (the stream reopened): nothing.
        assert_eq!(incoming(&mut rt, "k_2", now).signals, vec![Signal::Close { id: "k_2".into(), decline: true }]);
        assert!(incoming(&mut rt, "k_1", now).signals.is_empty());
        // The caller gave up: a missed call, said as one.
        let acts = rt.server_event("ended", &json!({ "call": "k_1", "reason": "hangup" }), now);
        assert_eq!(acts.say.as_deref(), Some("Missed call from Rexouium Fan."));
    }

    #[test]
    fn mute_before_the_call_starts_goes_with_it() {
        let now = Instant::now();
        let mut rt = CallsRuntime::default();
        let n = rt.dial("c_1", "Friend", now).unwrap();
        // Pressed while the relay servers are fetched: no worker has the call yet.
        assert!(rt.mute(true).worker.is_empty());
        assert!(matches!(rt.offer(n, vec![], None), Some(CallCommand::Offer { muted: true, .. })));
        rt.current(n).unwrap().worker = Some(1);
        assert_eq!(rt.mute(false).worker, vec![CallCommand::Mute { call: n, on: false }]);
        // Ended meanwhile: no offer goes.
        rt.hang_up();
        assert!(rt.offer(n, vec![], None).is_none());
    }

    #[test]
    fn phases_that_last_too_long_end() {
        let now = Instant::now();
        let mut rt = CallsRuntime::default();
        let n = calling(&mut rt, now);
        rt.created(n, Ok("k_1".into()));
        assert!(rt.deadlines(now + CALLING_FOR / 2).say.is_none());
        let acts = rt.deadlines(now + CALLING_FOR + Duration::from_secs(1));
        assert_eq!(acts.say.as_deref(), Some("Friend didn't answer."));
        assert_eq!(acts.signals, vec![Signal::Close { id: "k_1".into(), decline: false }]);
        assert_eq!(acts.worker, vec![CallCommand::Hangup { call: n }]);
        // A ring whose end never came stops, declined for the caller.
        incoming(&mut rt, "k_2", now);
        let acts = rt.deadlines(now + RINGING_FOR + Duration::from_secs(1));
        assert_eq!(acts.say.as_deref(), Some("Missed call from Rexouium Fan."));
        assert_eq!(acts.signals, vec![Signal::Close { id: "k_2".into(), decline: true }]);
        // Answered, but never connected.
        incoming(&mut rt, "k_3", now);
        rt.answer(None, now);
        let acts = rt.deadlines(now + CONNECTING_FOR + Duration::from_secs(1));
        assert_eq!(acts.say.as_deref(), Some("The call with Rexouium Fan could not connect."));
        assert!(rt.call.is_none());
    }

    /// Our call with "Friend" (or a friend's, `incoming_one`), connected.
    fn connected(incoming_one: bool, now: Instant) -> (CallsRuntime, u64) {
        let mut rt = CallsRuntime { identity: Some(("https://orbiters.example/api/".into(), "a".into())), ..Default::default() };
        let n = if incoming_one {
            incoming(&mut rt, "k_1", now);
            rt.answer(None, now);
            rt.call.as_ref().unwrap().number
        } else {
            let n = calling(&mut rt, now);
            rt.created(n, Ok("k_1".into()));
            rt.server_event("answered", &json!({ "call": "k_1", "answer": "v=0" }), now);
            n
        };
        rt.current(n).unwrap().worker = Some(1);
        rt.worker_event(CallEvent::Connected { call: n }, now);
        (rt, n)
    }

    /// A change of network: the caller offers another connection, once for both sides' asking, and the call stays connected
    /// all along, with its connection, whatever becomes of the new one.
    #[test]
    fn the_caller_offers_a_lost_call_another_connection() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let (mut rt, n) = connected(false, start);
        rt.streaming = Some((1, "a".into()));
        rt.stream_failures = 5;
        let acts = rt.worker_event(CallEvent::Lost { call: n }, at(1));
        assert_eq!((acts.again, acts.publish, acts.signals.len()), (Some(n), true, 0));
        assert!(rt.streaming.is_none() && rt.stream_failures == 0 && rt.call.as_ref().unwrap().lost, "the event stream is opened again");
        // The friend's side noticed too: the offer on its way is for both.
        let ask = json!({ "call": "k_1", "round": 1, "ask": true });
        assert_eq!(rt.server_event("again", &ask, at(2)).again, None);
        // Its relay servers did not come: the next time it is said again. The stream opened meanwhile stays.
        assert!(rt.offer_again(n, Relays::Failed("no".into())).worker.is_empty());
        rt.streaming = Some((2, "a".into()));
        assert_eq!(rt.worker_event(CallEvent::Lost { call: n }, at(3)).again, Some(n));
        assert!(rt.streaming.is_some());
        let step = AgainCommand::Offer { ice_servers: vec![] };
        assert_eq!(rt.offer_again(n, Relays::Got(vec![])).worker, vec![CallCommand::Again { call: n, round: 1, step }]);
        let acts = rt.worker_event(CallEvent::Again { call: n, round: 1, step: AgainEvent::Offer { sdp: "v=1".into() } }, at(3));
        assert_eq!(acts.signals, vec![Signal::Again { id: "k_1".into(), body: json!({ "round": 1, "offer": "v=1" }) }]);
        let c = candidate(1);
        let acts = rt.worker_event(CallEvent::Again { call: n, round: 1, step: AgainEvent::Candidate { candidate: c.clone() } }, at(3));
        assert_eq!(acts.signals, vec![Signal::Candidates { id: "k_1".into(), round: 1, candidates: vec![c.clone()] }]);
        // Nobody answers (it never came): offered anew when it is still needed. An answer to the earlier one is late.
        assert_eq!(rt.server_event("again", &ask, at(8)).again, Some(n));
        rt.offer_again(n, Relays::Got(vec![]));
        assert_eq!(rt.call.as_ref().map(|c| (c.phase, c.round)), Some((CallPhase::Connected, 2)));
        assert!(rt.server_event("again", &json!({ "call": "k_1", "round": 1, "answer": "late" }), at(8)).worker.is_empty());
        let step = AgainCommand::RemoteAnswer { sdp: "v=2".into() };
        let acts = rt.server_event("again", &json!({ "call": "k_1", "round": 2, "answer": "v=2" }), at(9));
        assert_eq!(acts.worker, vec![CallCommand::Again { call: n, round: 2, step }]);
        let step = AgainCommand::Candidates { candidates: vec![c.clone()] };
        let acts = rt.server_event("candidates", &json!({ "call": "k_1", "round": 2, "candidates": [c] }), at(9));
        assert_eq!(acts.worker, vec![CallCommand::Again { call: n, round: 2, step }]);
        assert!(rt.deadlines(at(1000)).say.is_none(), "it is connected: no phase runs out");
        // Of an earlier round: nothing. Of this one: the call goes over it.
        rt.worker_event(CallEvent::Again { call: n, round: 1, step: AgainEvent::Connected }, at(10));
        assert!(rt.call.as_ref().unwrap().lost);
        assert!(rt.worker_event(CallEvent::Again { call: n, round: 2, step: AgainEvent::Connected }, at(10)).publish);
        assert!(!rt.call.as_ref().unwrap().lost);
        // The caller answers no offer.
        assert!(rt.server_event("again", &json!({ "call": "k_1", "round": 3, "offer": "v=0" }), at(20)).worker.is_empty());
    }

    /// The friend's side asks for the offer, every time it is still needed, and answers the latest one.
    #[test]
    fn the_friend_asks_for_another_connection_and_answers() {
        let now = Instant::now();
        let (mut rt, n) = connected(true, now);
        for _ in 0..2 {
            let acts = rt.worker_event(CallEvent::Lost { call: n }, now);
            assert_eq!((acts.again, acts.signals), (None, vec![Signal::Again { id: "k_1".into(), body: json!({ "round": 1, "ask": true }) }]));
        }
        let offer = |round: u32| json!({ "call": "k_1", "round": round, "offer": "v=1", "ice_servers": [{ "urls": ["turn:b"], "username": "u", "credential": "p" }] });
        let acts = rt.server_event("again", &offer(2), now);
        let Some(CallCommand::Again { call, round: 2, step: AgainCommand::Answer { offer: sdp, ice_servers } }) = acts.worker.first() else { panic!("{:?}", acts.worker) };
        assert_eq!((*call, sdp.as_str(), ice_servers.len()), (n, "v=1", 1));
        assert!(rt.server_event("again", &offer(1), now).worker.is_empty() && rt.server_event("again", &offer(2), now).worker.is_empty(), "late, or twice");
        let acts = rt.worker_event(CallEvent::Again { call: n, round: 2, step: AgainEvent::Answer { sdp: "v=2".into() } }, now);
        assert_eq!(acts.signals, vec![Signal::Again { id: "k_1".into(), body: json!({ "round": 2, "answer": "v=2" }) }]);
        // Another call's, or one that only rings: nothing.
        assert!(rt.server_event("again", &json!({ "call": "k_2", "round": 9, "offer": "v=1" }), now).worker.is_empty());
        rt.hang_up();
        incoming(&mut rt, "k_3", now);
        assert!(rt.server_event("again", &json!({ "call": "k_3", "round": 1, "offer": "v=1" }), now).worker.is_empty());
    }

    #[test]
    fn how_calls_end_is_said() {
        let now = Instant::now();
        let mut rt = CallsRuntime::default();
        let n = calling(&mut rt, now);
        assert_eq!(rt.created(n, Err(Ending::Busy)).say.as_deref(), Some("Friend is on another call."));
        let n = calling(&mut rt, now);
        rt.created(n, Ok("k_1".into()));
        assert_eq!(rt.server_event("declined", &json!({ "call": "k_1" }), now).say.as_deref(), Some("Friend can't talk right now."));
        let n = calling(&mut rt, now);
        let acts = rt.worker_event(CallEvent::Ended { call: n, reason: EndReason::Unreachable }, now);
        assert_eq!(acts.say.as_deref(), Some("The call with Friend could not connect: this network seems to block calls."));
        incoming(&mut rt, "k_4", now);
        let acts = rt.hang_up();
        assert_eq!(acts.say.as_deref(), Some("Call from Rexouium Fan declined."));
        assert_eq!(acts.signals, vec![Signal::Close { id: "k_4".into(), decline: true }]);
        // Levels are published only when they move by a step.
        let n = calling(&mut rt, now);
        assert!(rt.worker_event(CallEvent::Levels { call: n, mic: 0.31, remote: 0.0 }, now).publish);
        assert!(!rt.worker_event(CallEvent::Levels { call: n, mic: 0.32, remote: 0.01 }, now).publish);
    }
}
