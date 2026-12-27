//! N4N0's calls: the call worker of Orbiters - N4N0 (protocol: `orbiters_core::call`, the call itself:
//! `contracts/Docs/n4n0-calls.md`). One WebRTC peer connection at a time with one two-way Opus track (48 kHz mono, about
//! 64 kbit/s while someone speaks, inband FEC); candidates trickle both ways as JSON lines. The microphone and the speaker open once the
//! call connects and close when it ends.
//!
//! Every command names its call (the service's number) and every event says which call it is about: a command for a
//! call that is over does nothing, and the service drops events of calls it ended.
//!
//! A connected call that changes networks, or hears nothing any more, is connected again beside the connection it has
//! (`Again`; both sides' versions must know how, which their descriptions say): this process notices and says so
//! (`Lost`), the service exchanges a new offer and answer, and the call goes over the new connection once it is there.
//!
//! The relay is reached over UDP, or over TCP or TLS (443 among them) where a network lets no UDP out (`tunnel`). The log
//! says which way a call went.
//!
//! `orbiters-call loopback` connects two calls inside this process over 127.0.0.1, sends a tone each way and checks
//! what arrives (no sound devices needed). `orbiters-call --no-sound` is the worker without sound devices (tests of the
//! protocol): its calls send silence and play nothing. `--play` and `--record` put files in the devices' place (`files`).

mod call;
mod files;
mod loopback;
mod opus;
mod protocol;
mod rate;
mod reports;
mod tunnel;

use call::{Call, Ends, MicQueue, PeerEvent, Tag};
use orbiters_core::call::{AgainCommand, AgainEvent, CallCommand, CallEvent, EndReason, IceCandidate, IceServer};
use orbiters_i18n::tr;
use orbiters_sound::Duplex;
use std::collections::VecDeque;
use std::io::{BufRead, Write};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

/// Where calls bind when the default route's interface cannot be found: every interface (loopback and link-local
/// left out).
const ANY_ADDR: &str = "0.0.0.0:0";
/// Where calls bind in a run that must not listen on the network (`ORBITERS_NO_NETWORK_LISTENING`, the agents' test
/// runs): a call there cannot reach anyone, but it starts, gathers and ends as any other, without Windows' firewall
/// asking the person over whatever they are doing.
const LOOPBACK_ADDR: &str = "127.0.0.1:0";
/// A call that has not connected by then is given up (it rings for 30 s at most).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(60);
/// A connected call that hears nothing for this long is over: the other side always sends (muted, or with its
/// microphone gone, a packet of a byte at least every second), so this is a call whose path died without a word.
const SILENT_CALL: Duration = Duration::from_secs(15);
/// The same for a call that can be connected again, which takes a moment.
const SILENT_AGAIN: Duration = Duration::from_secs(30);
/// Hearing nothing for this long, a call that can be connected again asks to be: three of the packets the other side sends
/// every second at least are missing.
const LOST_AFTER: Duration = Duration::from_secs(4);
/// How often it asks while it is not, and how often at most over a network it could do without (the call is still heard).
const LOST_EVERY: Duration = Duration::from_secs(5);
const LOST_MOST: u32 = 6;
/// How long a new connection has before another is asked for in its place (over TLS, on a bad network, it takes a few seconds).
const NEXT_LASTS: Duration = Duration::from_secs(10);
/// How often this computer's network is looked at during a call.
const ROUTE_EVERY: Duration = Duration::from_secs(2);
/// How often levels are sent while connected.
const LEVELS_EVERY: Duration = Duration::from_millis(200);
/// The longest command line: a description is a few kB.
const MAX_LINE: usize = 1 << 20;
/// Candidates kept for a call that has not started yet.
const EARLY_MOST: usize = 64;

fn emit(event: &CallEvent) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", event.to_line());
    let _ = out.flush();
}

fn error(call: u64, message: impl Into<String>) {
    emit(&CallEvent::Error { call, message: message.into() });
}

/// The local address of the interface the default route goes through, as a bind address: the only one whose
/// address the other side may learn. Nothing is sent (a UDP "connect" only picks the route). Loopback in a run that
/// must not listen on the network ([`LOOPBACK_ADDR`]).
fn default_route_addr() -> String {
    if orbiters_core::osc::no_network_listening() {
        return LOOPBACK_ADDR.to_string();
    }
    let probe = || -> std::io::Result<std::net::IpAddr> {
        let socket = std::net::UdpSocket::bind(ANY_ADDR)?;
        // A documentation address (RFC 5737): routed like any public one, never reached.
        socket.connect("192.0.2.1:9")?;
        Ok(socket.local_addr()?.ip())
    };
    match probe() {
        Ok(ip) if !ip.is_unspecified() && !ip.is_loopback() => format!("{ip}:0"),
        _ => ANY_ADDR.to_string(),
    }
}

/// How a call starts: as the caller, or answering an offer.
enum Role {
    Caller,
    Callee(String),
}

/// A call's sound devices while they are open.
trait Sound: Send {
    /// What is wrong with them now.
    fn trouble(&self) -> Option<String>;
}

impl Sound for Duplex {
    fn trouble(&self) -> Option<String> {
        self.error()
    }
}

impl Sound for files::Playing {
    fn trouble(&self) -> Option<String> {
        None
    }
}

/// Opens them: a microphone (`None`: the default one) into the queue, the sound heard to the output. May take seconds.
type Open = Arc<dyn Fn(Option<String>, Arc<MicQueue>, Arc<Mutex<VecDeque<f32>>>) -> anyhow::Result<Box<dyn Sound>> + Send + Sync>;

/// What a call's devices opened on their own thread came to.
type Opened = (u64, anyhow::Result<Box<dyn Sound>>);

/// What a connected call that can be connected again knows of its connection.
#[derive(Default)]
struct Watch {
    /// It failed.
    failed: bool,
    /// This computer reaches the network from another address than the call's.
    moved: bool,
    looked: Option<Instant>,
    /// When [`CallEvent::Lost`] was last said, and how often since the call was last well.
    told: Option<Instant>,
    times: u32,
}

impl Watch {
    /// Whether to say now that the call needs another connection, with nothing heard for `quiet`.
    fn asks(&mut self, quiet: Duration, now: Instant) -> bool {
        let silent = self.failed || quiet > LOST_AFTER;
        if !silent && !self.moved {
            (self.told, self.times) = (None, 0);
            return false;
        }
        if self.told.is_some_and(|t| now.saturating_duration_since(t) < LOST_EVERY) || (!silent && self.times >= LOST_MOST) {
            return false;
        }
        self.told = Some(now);
        self.times += 1;
        true
    }
}

struct Worker {
    events: UnboundedSender<(Tag, PeerEvent)>,
    opened: UnboundedSender<Opened>,
    call: Option<Call>,
    /// The connection being made beside the call's own.
    next: Option<Call>,
    watch: Watch,
    /// When the call's present connection was made.
    since: Instant,
    /// The highest call number seen: a command for an earlier call is late.
    latest: u64,
    connected: Option<Instant>,
    mic_device: Option<String>,
    audio: Option<Box<dyn Sound>>,
    /// The sound devices' last trouble said, so it is said once.
    audio_error: Option<String>,
    /// Candidates for a call whose offer or answer has not come yet.
    early: Option<(u64, Vec<IceCandidate>)>,
    /// `None`: calls open no sound device (`--no-sound`).
    open: Option<Open>,
}

impl Worker {
    /// Runs `command`; false when the worker should quit.
    async fn command(&mut self, command: CallCommand) -> bool {
        let current = self.call.as_ref().map(|c| c.id);
        match command {
            CallCommand::Offer { call, ice_servers, mic, muted, relay_only } => self.start(call, Role::Caller, &ice_servers, mic, muted, relay_only).await,
            CallCommand::Answer { call, offer, ice_servers, mic, muted, relay_only } => {
                self.start(call, Role::Callee(offer), &ice_servers, mic, muted, relay_only).await
            }
            CallCommand::RemoteAnswer { call, sdp } if current == Some(call) => {
                let c = self.call.as_mut().expect("current");
                if let Err(e) = c.remote_answer(sdp).await {
                    self.fail(tr!("The call's answer could not be used: {error}", error = format!("{e:#}"))).await;
                }
            }
            CallCommand::Candidates { call, candidates } if current == Some(call) => {
                self.call.as_mut().expect("current").add_candidates(candidates).await;
            }
            CallCommand::Candidates { call, candidates } if call > self.latest => {
                // For a call whose offer or answer is on its way: kept for it.
                match &mut self.early {
                    Some((id, kept)) if *id == call => kept.extend(candidates),
                    _ => self.early = Some((call, candidates)),
                }
                if let Some((_, kept)) = &mut self.early {
                    kept.truncate(EARLY_MOST);
                }
            }
            CallCommand::Mute { call, on } if current == Some(call) => {
                self.call.as_ref().expect("current").ends.muted.store(on, std::sync::atomic::Ordering::Relaxed);
            }
            CallCommand::Again { call, round, step } if current == Some(call) && self.connected.is_some() => self.again(round, step).await,
            CallCommand::Hangup { call } if current == Some(call) => self.end(EndReason::Hangup).await,
            CallCommand::Quit => {
                self.stop().await;
                return false;
            }
            // A command for a call that is over (or never started here): nothing to do.
            _ => {}
        }
        true
    }

    /// A new call (replacing any other, without a word): its offer, or its answer to `offer`.
    async fn start(&mut self, id: u64, role: Role, ice_servers: &[IceServer], mic: Option<String>, muted: bool, relay_only: bool) {
        if id <= self.latest {
            // Late: a newer call was started meanwhile.
            return;
        }
        self.latest = id;
        self.stop().await;
        self.mic_device = mic;
        let servers = protocol::servers(ice_servers);
        if servers.skipped > 0 {
            eprintln!("call: {} relay URL(s) left out (STUN over TLS, no credentials, or unreadable)", servers.skipped);
        }
        if relay_only && !servers.relay {
            error(id, tr("No relay server this computer can use was given: the call cannot start without showing your address."));
            emit(&CallEvent::Ended { call: id, reason: EndReason::Failed });
            return;
        }
        let mut call = match Call::new((id, 0), servers, relay_only, &default_route_addr(), Ends::default(), self.events.clone()).await {
            Ok(call) => call,
            Err(e) => {
                error(id, tr!("The call could not start: {error}", error = format!("{e:#}")));
                emit(&CallEvent::Ended { call: id, reason: EndReason::Failed });
                return;
            }
        };
        call.ends.muted.store(muted, std::sync::atomic::Ordering::Relaxed);
        let description = match role {
            Role::Caller => call.offer().await.map(|sdp| CallEvent::Offer { call: id, sdp }),
            Role::Callee(offer) => call.answer(offer).await.map(|sdp| CallEvent::Answer { call: id, sdp }),
        };
        match self.early.take() {
            Some((early_id, early)) if early_id == id => call.add_candidates(early).await,
            // For a call still to come: kept.
            Some((early_id, early)) if early_id > id => self.early = Some((early_id, early)),
            _ => {}
        }
        self.call = Some(call);
        match description {
            Ok(event) => emit(&event),
            Err(e) => self.fail(tr!("Could not set up the call: {error}", error = format!("{e:#}"))).await,
        }
    }

    /// A step of the call's connection number `round`, beside the one it has. What goes wrong with it is only logged: the
    /// call still has its own, and asks again ([`Watch`]).
    async fn again(&mut self, round: u32, step: AgainCommand) {
        let Some(call) = &mut self.call else { return };
        let (id, next) = (call.id, self.next.as_mut().filter(|n| n.round == round));
        let done = match step {
            AgainCommand::Offer { ice_servers } => self.begin_again(round, None, &ice_servers).await,
            AgainCommand::Answer { offer, ice_servers } => self.begin_again(round, Some(offer), &ice_servers).await,
            AgainCommand::RemoteAnswer { sdp } => match next {
                Some(next) => next.remote_answer(sdp).await,
                None => Ok(()),
            },
            AgainCommand::Candidates { candidates } => {
                // Those that come once the call goes over it are of use still.
                if let Some(to) = next.or((call.round == round).then_some(call)) {
                    to.add_candidates(candidates).await;
                }
                Ok(())
            }
        };
        if let Err(e) = done {
            eprintln!("call: {id} could not be connected again: {e:#}");
            self.drop_next();
        }
    }

    async fn begin_again(&mut self, round: u32, offer: Option<String>, ice_servers: &[IceServer]) -> anyhow::Result<()> {
        let Some(call) = &self.call else { return Ok(()) };
        if round <= call.round || self.next.as_ref().is_some_and(|n| round <= n.round) {
            // Late.
            return Ok(());
        }
        let (id, relay_only, ends) = (call.id, call.relay_only, call.ends.clone());
        self.drop_next();
        let servers = protocol::servers(ice_servers);
        anyhow::ensure!(!relay_only || servers.relay, "no relay to go through"); // i18n: not shown (the log)
        let mut next = Call::new((id, round), servers, relay_only, &default_route_addr(), ends, self.events.clone()).await?;
        let step = match offer {
            None => next.offer().await.map(|sdp| AgainEvent::Offer { sdp }),
            Some(offer) => next.answer(offer).await.map(|sdp| AgainEvent::Answer { sdp }),
        };
        self.next = Some(next);
        emit(&CallEvent::Again { call: id, round, step: step? });
        Ok(())
    }

    /// Closing says goodbye to the other side, over a way that may be gone: nothing waits for it.
    fn drop_next(&mut self) {
        if let Some(next) = self.next.take() {
            tokio::spawn(next.close());
        }
    }

    async fn next_event(&mut self, event: PeerEvent) {
        let Some((id, round)) = self.next.as_ref().map(|n| (n.id, n.round)) else { return };
        match event {
            PeerEvent::Candidate(candidate) => emit(&CallEvent::Again { call: id, round, step: AgainEvent::Candidate { candidate } }),
            PeerEvent::Gathered => {}
            PeerEvent::Ended(_) => self.drop_next(),
            PeerEvent::Connected => {
                let Some(mut before) = std::mem::replace(&mut self.call, self.next.take()) else { return };
                // The microphone is the new connection's from here on.
                before.stop_sending();
                tokio::spawn(before.close());
                (self.watch, self.since) = (Watch::default(), Instant::now());
                emit(&CallEvent::Again { call: id, round, step: AgainEvent::Connected });
                let call = self.call.as_mut().expect("just put there");
                if let Some(path) = call.path().await {
                    eprintln!("call: connected again {}", path.name);
                }
                if let Err(e) = call.start_sending().await {
                    error(id, tr!("The call's audio could not be sent: {error}", error = format!("{e:#}")));
                }
            }
        }
    }

    async fn fail(&mut self, message: String) {
        let id = self.call.as_ref().map(|c| c.id).unwrap_or_default();
        error(id, message);
        self.end(EndReason::Failed).await;
    }

    /// Ends the call (if any) and says so.
    async fn end(&mut self, reason: EndReason) {
        if let Some(id) = self.call.as_ref().map(|c| c.id) {
            self.stop().await;
            emit(&CallEvent::Ended { call: id, reason });
        }
    }

    async fn stop(&mut self) {
        if let Some(audio) = self.audio.take() {
            close(audio);
        }
        self.audio_error = None;
        self.watch = Watch::default();
        self.drop_next();
        let connected = self.connected.take();
        if let Some(call) = self.call.take() {
            if let (Some(since), Some(path)) = (connected, call.path().await) {
                let (seconds, kb) = (since.elapsed().as_secs(), |bytes: u64| bytes / 1000);
                eprintln!("call: over after {seconds} s, {}: {} kB sent, {} kB received, {} ms there and back, last at {} kbit/s", path.name, kb(path.sent), kb(path.received), path.round_trip, call.bitrate.load(Ordering::Relaxed) / 1000);
            }
            call.close().await;
        }
    }

    async fn call_event(&mut self, tag: Tag, event: PeerEvent) {
        if self.next.as_ref().is_some_and(|n| (n.id, n.round) == tag) {
            return self.next_event(event).await;
        }
        if self.call.as_ref().is_none_or(|c| (c.id, c.round) != tag) {
            // From a call already ended, or a connection it no longer goes over.
            return;
        }
        let id = tag.0;
        match event {
            PeerEvent::Candidate(candidate) => emit(&CallEvent::Candidate { call: id, candidate }),
            PeerEvent::Gathered => {
                let call = self.call.as_ref().expect("checked above");
                if call.relay_only && call.found.relay.load(std::sync::atomic::Ordering::Relaxed) == 0 && self.connected.is_none() {
                    // Waiting longer changes nothing: no relay answered.
                    error(id, tr("The call relay could not be reached: this network may block calls."));
                    self.end(EndReason::Unreachable).await;
                }
            }
            PeerEvent::Connected => {
                self.since = Instant::now();
                self.connected = Some(self.since);
                emit(&CallEvent::Connected { call: id });
                let call = self.call.as_mut().expect("checked above");
                if let Some(path) = call.path().await {
                    eprintln!("call: connected {}", path.name);
                }
                if let Err(e) = call.start_sending().await {
                    error(id, tr!("The call's audio could not be sent: {error}", error = format!("{e:#}")));
                }
                // On a thread of its own (N4N-5): the next command is not kept waiting for a device that is slow to open.
                if let Some(open) = self.open.clone() {
                    let (mic, speaker, device, opened) = (call.ends.mic.clone(), call.ends.speaker.clone(), self.mic_device.clone(), self.opened.clone());
                    tokio::task::spawn_blocking(move || {
                        let _ = opened.send((id, open(device, mic, speaker)));
                    });
                }
            }
            PeerEvent::Ended(EndReason::Failed) if self.connected.is_some() && self.call.as_ref().is_some_and(|c| c.again) => self.watch.failed = true,
            // The other side already goes over the next one.
            PeerEvent::Ended(EndReason::Closed) if self.next.is_some() => self.watch.failed = true,
            PeerEvent::Ended(EndReason::Failed) => {
                let reason = self.call.as_ref().map(|c| if self.connected.is_some() { EndReason::Failed } else { c.failure() }).unwrap_or(EndReason::Failed);
                self.end(reason).await;
            }
            PeerEvent::Ended(reason) => self.end(reason).await,
        }
    }

    /// The devices opened for call `id` are there, or are not: a call that ended meanwhile has none.
    fn audio_opened(&mut self, (id, opened): Opened) {
        match opened {
            Ok(audio) if self.call.as_ref().is_some_and(|c| c.id == id) => self.audio = Some(audio),
            Ok(late) => close(late),
            Err(e) if self.call.as_ref().is_some_and(|c| c.id == id) => error(id, tr!("The call's sound could not start: {error}", error = format!("{e:#}"))),
            Err(_) => {}
        }
    }

    async fn tick(&mut self) {
        let Some(call) = &self.call else { return };
        let id = call.id;
        if self.connected.is_some() {
            let (mic, remote) = call.ends.levels.take();
            emit(&CallEvent::Levels { call: id, mic, remote });
            if let Some(trouble) = self.audio.as_ref().and_then(|a| a.trouble()) {
                if self.audio_error.as_ref() != Some(&trouble) {
                    error(id, tr!("Call sound: {trouble}", trouble = trouble));
                    self.audio_error = Some(trouble);
                }
            }
            let quiet = call.quiet_for(self.since);
            let most = if call.again { SILENT_AGAIN } else { SILENT_CALL };
            if quiet > most {
                error(id, tr!("Nothing came from the other side for {seconds} s: the call dropped.", seconds = most.as_secs()));
                return self.end(EndReason::Failed).await;
            }
            if call.again {
                let now = Instant::now();
                if self.watch.looked.is_none_or(|t| now.saturating_duration_since(t) >= ROUTE_EVERY) {
                    let from = default_route_addr();
                    self.watch.looked = Some(now);
                    // With no network at all there is nothing to connect over yet.
                    self.watch.moved = from != ANY_ADDR && from != call.udp_addr; // network: not a socket
                }
                let under_way = self.next.as_ref().is_some_and(|n| n.started.elapsed() < NEXT_LASTS);
                if !under_way && self.watch.asks(quiet, now) {
                    eprintln!("call: needs another connection ({})", if self.watch.moved { "this computer changed networks" } else { "nothing is heard" });
                    emit(&CallEvent::Lost { call: id });
                }
            }
        } else if call.started.elapsed() > CONNECT_TIMEOUT {
            let reason = call.failure();
            error(id, tr("The call did not connect."));
            self.end(reason).await;
        }
    }
}

/// The microphone (`device`, else the default one) into the call and the call to the default output. The devices
/// open on a thread of their own, which takes the default microphone when the chosen one fails, follows a default
/// output that changes and reopens a device that goes away; with no sound at all the call goes on, unheard.
fn open_audio(device: Option<String>, mic: Arc<MicQueue>, speaker: Arc<Mutex<VecDeque<f32>>>) -> anyhow::Result<Box<dyn Sound>> {
    // Waits up to 3 s for the devices.
    Ok(Box::new(Duplex::start(device, move |samples: &[f32]| mic.push(samples), speaker)?))
}

/// Closing waits for the devices' thread, which may be opening one again.
fn close(audio: Box<dyn Sound>) {
    tokio::task::spawn_blocking(move || drop(audio));
}

/// WebRTC's warnings and errors (a relay URL it skips, a socket it could not bind) on stderr, which the service logs.
struct Log;

impl log::Log for Log {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("call: {} {}: {}", record.level(), record.target(), record.args());
        }
    }

    fn flush(&self) {}
}

/// One line of `input` into `line`, at most [`MAX_LINE`] bytes: a longer one is skipped whole (`Err` with its
/// length). `None` at the end.
fn read_line(input: &mut impl BufRead, line: &mut Vec<u8>) -> Option<Result<(), usize>> {
    line.clear();
    let mut skipped = 0usize;
    let mut any = false;
    loop {
        let buf = match input.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
        if buf.is_empty() {
            return any.then_some(if skipped > 0 { Err(skipped) } else { Ok(()) });
        }
        any = true;
        let newline = buf.iter().position(|&b| b == b'\n');
        let chunk = &buf[..newline.unwrap_or(buf.len())];
        if skipped == 0 && line.len() + chunk.len() <= MAX_LINE {
            line.extend_from_slice(chunk);
        } else {
            skipped += line.len() + chunk.len();
            line.clear();
        }
        let used = newline.map_or(buf.len(), |i| i + 1);
        input.consume(used);
        if newline.is_some() {
            return Some(if skipped > 0 { Err(skipped) } else { Ok(()) });
        }
    }
}

enum Input {
    Command(CallCommand),
    StdinClosed,
}

async fn serve(open: Option<Open>) {
    let (inputs, mut input_rx) = unbounded_channel();
    // A thread of its own: tokio's stdin would hold the runtime open at exit.
    let _ = std::thread::Builder::new().name("stdin".into()).spawn(move || {
        let mut stdin = std::io::stdin().lock();
        let mut line = Vec::new();
        while let Some(read) = read_line(&mut stdin, &mut line) {
            if let Err(bytes) = read {
                eprintln!("call: a command of {bytes} bytes was too long, skipped");
                continue;
            }
            let text = String::from_utf8_lossy(&line);
            if text.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<CallCommand>(&text) {
                Ok(c) => {
                    if inputs.send(Input::Command(c)).is_err() {
                        return;
                    }
                }
                // Not the line: it may hold a description (addresses) or relay credentials.
                Err(e) => eprintln!("call: unreadable command ({} bytes): {e}", line.len()),
            }
        }
        let _ = inputs.send(Input::StdinClosed);
    });
    let (events, mut event_rx) = unbounded_channel();
    let (opened, mut opened_rx) = unbounded_channel();
    let mut worker = Worker { events, opened, call: None, next: None, watch: Watch::default(), since: Instant::now(), latest: 0, connected: None, mic_device: None, audio: None, audio_error: None, early: None, open };
    let mut ticker = tokio::time::interval(LEVELS_EVERY);
    emit(&CallEvent::Ready);
    loop {
        tokio::select! {
            input = input_rx.recv() => match input {
                Some(Input::Command(c)) => {
                    if !worker.command(c).await {
                        break;
                    }
                }
                Some(Input::StdinClosed) | None => {
                    worker.stop().await;
                    break;
                }
            },
            Some((id, event)) = event_rx.recv() => worker.call_event(id, event).await,
            Some(opened) = opened_rx.recv() => worker.audio_opened(opened),
            _ = ticker.tick() => worker.tick().await,
        }
    }
}

fn main() {
    // The release's version, for the libraries too (orbiters-version says why it is given here).
    orbiters_version::set(env!("ORBITERS_VERSION"));
    orbiters_core::panic_log::install();
    orbiters_core::leave_with_parent();
    // What it reports is written in the language of the app that reads it.
    orbiters_core::settings::Settings::speak_saved_language();
    let args: Vec<String> = std::env::args().skip(1).collect();
    static LOG: Log = Log;
    if log::set_logger(&LOG).is_ok() {
        log::set_max_level(log::LevelFilter::Warn);
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("call: {e}");
            std::process::exit(1);
        }
    };
    if args.first().map(String::as_str) == Some("loopback") {
        match runtime.block_on(loopback::run(Duration::from_secs(3))) {
            Ok(report) => {
                println!("{report}");
                std::process::exit(if report.passed() { 0 } else { 1 });
            }
            Err(e) => {
                eprintln!("loopback: {e:#}");
                std::process::exit(1);
            }
        }
    }
    let file = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).map(std::path::PathBuf::from);
    let files = files::Files { play: file("--play"), record: file("--record") };
    let open: Option<Open> = if files.play.is_some() || files.record.is_some() {
        Some(Arc::new(move |_, mic, speaker| Ok(Box::new(files.start(mic, speaker)?) as Box<dyn Sound>)))
    } else if args.iter().any(|a| a == "--no-sound") {
        None
    } else {
        Some(Arc::new(open_audio))
    };
    runtime.block_on(serve(open));
    // The stdin thread may still be waiting for a line.
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(input: &str) -> Vec<Result<String, usize>> {
        let mut reader = std::io::BufReader::with_capacity(16, input.as_bytes());
        let mut line = Vec::new();
        let mut out = Vec::new();
        while let Some(read) = read_line(&mut reader, &mut line) {
            out.push(read.map(|()| String::from_utf8(line.clone()).unwrap()));
        }
        out
    }

    /// A run that must not listen on the network (the agents' test runs, `ORBITERS_NO_NETWORK_LISTENING`) binds its calls to
    /// loopback: Windows' firewall then asks nobody, and the calls of the tests below start, gather and end all the same.
    #[test]
    fn a_run_that_must_not_listen_binds_calls_to_loopback() {
        if orbiters_core::osc::no_network_listening() {
            assert_eq!(default_route_addr(), LOOPBACK_ADDR);
        }
    }

    #[test]
    fn lines_are_read_whole_and_bounded() {
        assert_eq!(lines("a\nbb\n\nccc"), vec![Ok("a".into()), Ok("bb".into()), Ok("".into()), Ok("ccc".into())]);
        let long = format!("{}\nnext\n", "x".repeat(MAX_LINE + 10));
        let read = lines(&long);
        assert!(read[0].is_err(), "a line past the limit is skipped");
        assert_eq!(read[1], Ok("next".into()));
    }

    fn worker() -> (Worker, tokio::sync::mpsc::UnboundedReceiver<(Tag, PeerEvent)>) {
        let (events, rx) = unbounded_channel();
        let opened = unbounded_channel().0;
        (Worker { events, opened, call: None, next: None, watch: Watch::default(), since: Instant::now(), latest: 0, connected: None, mic_device: None, audio: None, audio_error: None, early: None, open: None }, rx)
    }

    fn offer(call: u64) -> CallCommand {
        CallCommand::Offer { call, ice_servers: vec![], mic: None, muted: false, relay_only: false }
    }

    /// Devices that open when they are let; how many are open.
    struct Slow(Arc<std::sync::atomic::AtomicUsize>);

    impl Sound for Slow {
        fn trouble(&self) -> Option<String> {
            None
        }
    }

    impl Drop for Slow {
        fn drop(&mut self) {
            self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// N4N-5: a connected call is muted, left and replaced while its sound devices open; those that come late are closed again, and
    /// never become the next call's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn slow_sound_devices_hold_no_command() {
        use std::sync::atomic::Ordering;
        let (mut w, _rx) = worker();
        let open = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let opens = open.clone();
        // One opening after the other, each held until it is let go. (20 s: a command that waits for its device fails the count
        // below, it does not hang the test.)
        let (begins, mut begun) = unbounded_channel();
        let (let_go, held) = std::sync::mpsc::channel::<()>();
        let held = std::sync::Mutex::new(held);
        w.open = Some(Arc::new(move |_, _, _| {
            let held = held.lock().unwrap();
            let _ = begins.send(());
            let _ = held.recv_timeout(Duration::from_secs(20));
            opens.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(Slow(opens.clone())) as Box<dyn Sound>)
        }));
        let (opened, mut opened_rx) = unbounded_channel();
        w.opened = opened;
        w.command(offer(1)).await;
        w.call_event((1, 0), PeerEvent::Connected).await;
        begun.recv().await.unwrap();
        w.command(CallCommand::Mute { call: 1, on: true }).await;
        assert!(w.call.as_ref().unwrap().ends.muted.load(Ordering::Relaxed));
        w.command(CallCommand::Hangup { call: 1 }).await;
        assert_eq!(open.load(Ordering::SeqCst), 0, "no command waited for the device");
        assert!(w.call.is_none());
        // The next call, whose devices come after the first one's.
        w.command(offer(2)).await;
        w.call_event((2, 0), PeerEvent::Connected).await;
        let_go.send(()).unwrap();
        let first = opened_rx.recv().await.unwrap();
        assert_eq!(first.0, 1);
        w.audio_opened(first);
        assert!(w.audio.is_none(), "another call's");
        let_go.send(()).unwrap();
        let second = opened_rx.recv().await.unwrap();
        w.audio_opened(second);
        assert!(w.audio.is_some());
        while open.load(Ordering::SeqCst) > 1 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        w.command(CallCommand::Hangup { call: 2 }).await;
        while open.load(Ordering::SeqCst) > 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn late_commands_do_nothing() {
        let (mut w, _rx) = worker();
        assert!(w.command(CallCommand::Offer { call: 2, ice_servers: vec![], mic: None, muted: true, relay_only: false }).await);
        assert_eq!(w.call.as_ref().map(|c| c.id), Some(2));
        assert!(w.call.as_ref().unwrap().ends.muted.load(std::sync::atomic::Ordering::Relaxed), "muted from the start");
        // An earlier call's offer, answer, mute and hang-up change nothing.
        w.command(CallCommand::Offer { call: 1, ice_servers: vec![], mic: None, muted: false, relay_only: false }).await;
        w.command(CallCommand::Mute { call: 1, on: false }).await;
        w.command(CallCommand::Hangup { call: 1 }).await;
        assert_eq!(w.call.as_ref().map(|c| c.id), Some(2));
        assert!(w.call.as_ref().unwrap().ends.muted.load(std::sync::atomic::Ordering::Relaxed));
        // Candidates for the next call wait for it.
        w.command(CallCommand::Candidates {
            call: 3,
            candidates: vec![IceCandidate { candidate: "candidate:1 1 udp 1 127.0.0.1 9 typ host".into(), ..Default::default() }],
        })
        .await;
        assert_eq!(w.early.as_ref().map(|(id, c)| (*id, c.len())), Some((3, 1)));
        w.command(CallCommand::Hangup { call: 2 }).await;
        assert!(w.call.is_none());
        assert!(!w.command(CallCommand::Quit).await);
    }

    /// Silence, a failed connection or another network asks for a connection at once, then every five seconds; over another
    /// network with the call still heard, only a few times.
    #[test]
    fn a_call_asks_to_be_connected_again() {
        let (start, heard) = (Instant::now(), Duration::from_millis(900));
        let at = |s: u64| start + Duration::from_secs(s);
        let mut watch = Watch::default();
        assert!(!watch.asks(heard, start) && !watch.asks(LOST_AFTER, at(1)));
        let gone = LOST_AFTER + Duration::from_millis(1);
        assert!(watch.asks(gone, at(2)) && !watch.asks(gone, at(6)) && watch.asks(gone, at(7)));
        // Heard again: the next time counts from there.
        assert!(!watch.asks(heard, at(8)) && watch.asks(gone, at(9)));
        let mut moved = Watch { moved: true, ..Default::default() };
        assert_eq!((0..100).filter(|&s| moved.asks(heard, at(s))).count(), LOST_MOST as usize);
        assert!(Watch { failed: true, ..Default::default() }.asks(heard, start));
    }

    type Side = (Worker, tokio::sync::mpsc::UnboundedReceiver<(Tag, PeerEvent)>);

    /// Passes the two sides' candidates between their connections number `round` until both are connected.
    async fn join(a: &mut Side, b: &mut Side, round: u32) {
        let mut connected = 0;
        while connected < 2 {
            let (of_a, (tag, event)) = tokio::time::timeout(Duration::from_secs(20), async {
                tokio::select! {
                    Some(said) = a.1.recv() => (true, said),
                    Some(said) = b.1.recv() => (false, said),
                }
            })
            .await
            .expect("connected in time");
            let (from, to) = if of_a { (&mut a.0, &mut b.0) } else { (&mut b.0, &mut a.0) };
            match event {
                PeerEvent::Candidate(candidate) if tag.1 == round => {
                    let call = to.next.as_mut().filter(|n| n.round == round).or(to.call.as_mut().filter(|c| c.round == round));
                    call.unwrap().add_candidates(vec![candidate]).await;
                }
                event => {
                    connected += u32::from(matches!(event, PeerEvent::Connected));
                    from.call_event(tag, event).await;
                }
            }
        }
    }

    /// A tone into `from`, until `to` hears it.
    async fn heard(from: &Worker, to: &Worker) -> bool {
        heard_within(from, to, 200).await
    }

    /// The same for so many turns of 20 ms at most.
    async fn heard_within(from: &Worker, to: &Worker, turns: usize) -> bool {
        let (mic, speaker) = (&from.call.as_ref().unwrap().ends.mic, &to.call.as_ref().unwrap().ends.speaker);
        speaker.lock().unwrap().clear();
        for i in 0..turns {
            mic.push(&(0..960).map(|n| 0.3 * ((i * 960 + n) as f32 * 0.06).sin()).collect::<Vec<f32>>());
            tokio::time::sleep(Duration::from_millis(20)).await;
            if speaker.lock().unwrap().iter().any(|v| v.abs() > 0.1) {
                return true;
            }
        }
        false
    }

    /// Two workers in a call: a second connection is made beside the first and the call goes over it, muted as it was; steps
    /// of an earlier one change nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_connected_call_goes_on_over_another_connection() {
        let (mut a, mut b) = (worker(), worker());
        a.0.command(offer(1)).await;
        let sdp = a.0.call.as_ref().unwrap().local_sdp().await.unwrap();
        b.0.command(CallCommand::Answer { call: 1, offer: sdp, ice_servers: vec![], mic: None, muted: false, relay_only: false }).await;
        let sdp = b.0.call.as_ref().unwrap().local_sdp().await.unwrap();
        a.0.command(CallCommand::RemoteAnswer { call: 1, sdp }).await;
        join(&mut a, &mut b, 0).await;
        assert!(a.0.call.as_ref().unwrap().again && b.0.call.as_ref().unwrap().again);
        assert!(heard(&a.0, &b.0).await);
        b.0.command(CallCommand::Mute { call: 1, on: true }).await;

        a.0.command(CallCommand::Again { call: 1, round: 2, step: AgainCommand::Offer { ice_servers: vec![] } }).await;
        // An earlier round comes late: the one under way stays.
        a.0.command(CallCommand::Again { call: 1, round: 1, step: AgainCommand::Offer { ice_servers: vec![] } }).await;
        assert_eq!(a.0.next.as_ref().map(|n| n.round), Some(2));
        // Unanswered so far: the call goes on over the connection it has.
        assert!(heard(&a.0, &b.0).await);
        let sdp = a.0.next.as_ref().unwrap().local_sdp().await.unwrap();
        b.0.command(CallCommand::Again { call: 1, round: 2, step: AgainCommand::Answer { offer: sdp, ice_servers: vec![] } }).await;
        let sdp = b.0.next.as_ref().unwrap().local_sdp().await.unwrap();
        a.0.command(CallCommand::Again { call: 1, round: 1, step: AgainCommand::RemoteAnswer { sdp: "late".into() } }).await;
        assert_eq!(a.0.call.as_ref().map(|c| c.round), Some(0), "the call has its first connection meanwhile");
        a.0.command(CallCommand::Again { call: 1, round: 2, step: AgainCommand::RemoteAnswer { sdp } }).await;
        join(&mut a, &mut b, 2).await;
        for w in [&a.0, &b.0] {
            assert!(w.next.is_none() && w.call.as_ref().is_some_and(|c| c.round == 2) && w.connected.is_some());
        }
        assert!(heard(&a.0, &b.0).await);
        assert!(!heard_within(&b.0, &a.0, 25).await, "muted still");
        // A candidate of the first connection, late: of no use, and no harm.
        let late = IceCandidate { candidate: "candidate:1 1 udp 1 127.0.0.1 9 typ host".into(), sdp_mid: Some("0".into()), sdp_mline_index: Some(0), ..Default::default() };
        b.0.command(CallCommand::Candidates { call: 1, candidates: vec![late] }).await;
        assert!(heard(&a.0, &b.0).await);
        // The first connection's end is not the call's.
        a.0.call_event((1, 0), PeerEvent::Ended(EndReason::Closed)).await;
        assert!(a.0.call.is_some());
        for side in [&mut a.0, &mut b.0] {
            side.command(CallCommand::Hangup { call: 1 }).await;
        }
    }

    /// A friend whose version cannot connect a call again: this side never asks to, and keeps the connection it has for as long
    /// as an earlier version does.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_earlier_version_is_never_asked_to_connect_again() {
        let (mut a, mut b) = (worker(), worker());
        a.0.command(offer(1)).await;
        let sdp = a.0.call.as_ref().unwrap().local_sdp().await.unwrap();
        b.0.command(CallCommand::Answer { call: 1, offer: sdp, ice_servers: vec![], mic: None, muted: false, relay_only: false }).await;
        let sdp: String = b.0.call.as_ref().unwrap().local_sdp().await.unwrap().split_inclusive('\n').filter(|l| !l.starts_with("a=x-orbiters")).collect();
        a.0.command(CallCommand::RemoteAnswer { call: 1, sdp }).await;
        join(&mut a, &mut b, 0).await;
        assert!(heard(&a.0, &b.0).await);
        // Connected and last heard that much earlier.
        a.0.since -= LOST_AFTER * 2;
        a.0.call.as_mut().unwrap().started -= LOST_AFTER * 2;
        assert!(a.0.call.as_ref().unwrap().quiet_for(a.0.since) > LOST_AFTER);
        a.0.watch.moved = true;
        a.0.tick().await;
        assert!(a.0.call.is_some() && a.0.watch.told.is_none() && a.0.next.is_none());
        for side in [&mut a.0, &mut b.0] {
            side.command(CallCommand::Hangup { call: 1 }).await;
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_relay_only_call_needs_a_relay() {
        let (mut w, _rx) = worker();
        let stun = vec![IceServer { urls: vec!["stun:stun.example:3478".into()], ..Default::default() }];
        w.command(CallCommand::Offer { call: 1, ice_servers: stun, mic: None, muted: false, relay_only: true }).await;
        assert!(w.call.is_none(), "no call without a relay: nothing would hide this computer's address");
        assert_eq!(w.latest, 1);
    }
}
