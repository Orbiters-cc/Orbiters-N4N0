//! The sockets of the routes that run ([`orbiters_n4n0_core::routes::engine`] says what becomes of each message). Without a route there
//! is no [`Running`]: no socket, no thread. With one: a thread for each port listened to, asleep until something arrives, and one for
//! what comes from the avatar and for what waits, asleep while nothing does.
//!
//! N4N0's own hearing of VRChat never waits for a route: its thread leaves a copy of what the routes take in a short queue
//! ([`Tap::avatar`]) and goes on; a full queue loses the route's copy, nothing of N4N0's.

use orbiters_core::locks::*;
use orbiters_core::osc::{messages_in, route_listener, route_sender, OscValue, AVATAR_CHANGE};
use orbiters_n4n0_core::routes::engine::{Engine, Live, Out, Source};
use orbiters_n4n0_core::routes::{From, Glob, Here, Place, Route};
use rosc::{OscMessage, OscPacket, OscType};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// What arrives in one datagram of VRChat's, so many times: more than a second of the busiest avatar.
const QUEUE: usize = 1_024;
/// VRChat's place is asked for no more often.
const TARGET_EVERY: u64 = 1_000;
/// A bundle for VRChat is cut there, well under what a datagram holds.
const BUNDLE: usize = 64;

/// What the routes ask of the app.
pub(crate) trait World: Send + Sync + 'static {
    /// Where VRChat takes OSC.
    fn vrchat(&self) -> Option<SocketAddr>;
    /// These routes went in a circle and stopped.
    fn circled(&self, ids: Vec<u64>);
}

enum Job {
    Avatar(Vec<OscMessage>),
    /// Something waits for a time sooner than the thread sleeps to.
    Look,
}

struct Ear {
    stop: Arc<AtomicBool>,
    others: bool,
    at: SocketAddr,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Ear {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Its own thread may let go of it last, and does not wait for itself.
        let Some(thread) = self.thread.take().filter(|t| t.thread().id() != std::thread::current().id()) else { return };
        // A word of its own wakes it. One can be lost only when others are waiting to be read, which wake it too.
        let bell = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0));
        while !thread.is_finished() {
            if let Ok(bell) = &bell {
                let _ = bell.send_to(&[0], self.at);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let _ = thread.join();
    }
}

/// What the receiving threads share.
struct Shared {
    world: Arc<dyn World>,
    began: Instant,
    engine: Mutex<Senders>,
    /// Where VRChat is, and when that was asked.
    target: Mutex<(Option<SocketAddr>, Option<u64>)>,
    jobs: SyncSender<Job>,
    stop: AtomicBool,
    /// Until when the worker sleeps, on the clock of [`Shared::now`]; `u64::MAX`: until a job.
    sleeps: AtomicU64,
}

struct Senders {
    engine: Engine,
    here: UdpSocket,
    devices: HashMap<SocketAddr, UdpSocket>,
    out: Vec<Out>,
}

pub(crate) struct Running {
    shared: Arc<Shared>,
    ears: HashMap<u16, Ear>,
    worker: Option<JoinHandle<()>>,
}

/// What the avatar's routes take, on its own: N4N0's receiving thread waits for nothing of theirs.
pub(crate) struct Tap {
    takes: Vec<Glob>,
    jobs: SyncSender<Job>,
}

impl Tap {
    /// What VRChat just said, on N4N0's own receiving thread: a copy of what the routes take goes in the queue, or is lost.
    pub(crate) fn avatar(&self, said: &[(String, Vec<OscValue>)]) {
        let taken: Vec<OscMessage> = said
            .iter()
            .filter(|(address, _)| address == AVATAR_CHANGE || self.takes.iter().any(|g| g.takes(address).is_some()))
            .map(|(address, values)| OscMessage { addr: address.clone(), args: values.iter().map(as_osc).collect() })
            .collect();
        if !taken.is_empty() {
            let _ = self.jobs.try_send(Job::Avatar(taken));
        }
    }
}

impl Shared {
    fn now(&self) -> u64 {
        self.began.elapsed().as_millis() as u64
    }

    fn vrchat(&self, now: u64) -> Option<SocketAddr> {
        let (known, at) = *self.target.locked();
        if at.is_some_and(|at| now.saturating_sub(at) < TARGET_EVERY) {
            return known;
        }
        let found = self.world.vrchat();
        *self.target.locked() = (found, Some(now));
        found
    }

    fn take(&self, source: Source, sender: Ipv4Addr, came: &[OscMessage]) {
        let vrchat = self.vrchat(self.now());
        let due = {
            let mut s = self.engine.locked();
            let now = self.now();
            let mut out = std::mem::take(&mut s.out);
            s.engine.take(source, sender, came, now, &mut out);
            s.send(&mut out, vrchat);
            s.out = out;
            s.engine.due()
        };
        if due.is_some_and(|due| due < self.sleeps.load(Ordering::Acquire)) {
            // A full queue keeps the worker awake, which looks after each job.
            let _ = self.jobs.try_send(Job::Look);
        }
    }

    /// What waited and may go now; how long to sleep; the routes that stopped since.
    fn late(&self, stopped: &mut Vec<u64>) -> (Option<u64>, Vec<u64>) {
        let vrchat = self.vrchat(self.now());
        let mut s = self.engine.locked();
        let now = self.now();
        let mut out = std::mem::take(&mut s.out);
        let next = s.engine.late(now, &mut out);
        s.send(&mut out, vrchat);
        s.out = out;
        self.sleeps.store(next.map_or(u64::MAX, |ms| now + ms), Ordering::Release);
        let new: Vec<u64> = s.engine.circled().into_iter().filter(|id| !stopped.contains(id)).collect();
        stopped.extend(&new);
        (next, new)
    }

    fn work(&self, jobs: &Receiver<Job>) {
        let mut stopped = Vec::new();
        let mut wait: Option<u64> = None;
        loop {
            let job = match wait {
                Some(ms) => jobs.recv_timeout(Duration::from_millis(ms)),
                None => jobs.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            if self.stop.load(Ordering::Acquire) {
                return;
            }
            match job {
                Ok(Job::Avatar(came)) => {
                    if came.iter().any(|m| m.addr == AVATAR_CHANGE) {
                        self.engine.locked().engine.avatar_changed();
                    }
                    self.take(Source::Avatar, Ipv4Addr::LOCALHOST, &came);
                }
                Ok(Job::Look) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            // Nothing waits: nothing to look through.
            let looks = self.engine.locked().engine.due().is_some() || wait.is_some();
            let new = if looks {
                let (next, new) = self.late(&mut stopped);
                wait = next;
                new
            } else {
                Vec::new()
            };
            if !new.is_empty() {
                self.world.circled(new);
            }
        }
    }

    fn listen(&self, port: u16, socket: &UdpSocket, stop: &AtomicBool) {
        let mut buf = vec![0u8; 65_536];
        loop {
            let got = socket.recv_from(&mut buf);
            if stop.load(Ordering::Acquire) {
                return;
            }
            match got {
                Ok((n, from)) => {
                    let IpAddr::V4(from) = from.ip() else { continue };
                    let came = messages_in(&buf[..n]);
                    if !came.is_empty() {
                        self.take(Source::Port(port), from, &came);
                    }
                }
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    }
}

impl Senders {
    /// Sends `out` and empties it. What goes to VRChat at once goes as one, so that it takes it in one frame. A datagram nobody takes is
    /// lost, as OSC is.
    fn send(&mut self, out: &mut Vec<Out>, vrchat: Option<SocketAddr>) {
        if out.is_empty() {
            return;
        }
        let mut avatar: Vec<OscPacket> = Vec::new();
        for o in out.drain(..) {
            let packet = OscPacket::Message(o.message);
            match o.to {
                Place::Avatar => avatar.push(packet),
                Place::Port { port } => self.goes(SocketAddr::from((Ipv4Addr::LOCALHOST, port)), &packet),
                Place::Device { ip, port } => self.goes(SocketAddr::from((ip, port)), &packet),
            }
        }
        let Some(vrchat) = vrchat else { return };
        while !avatar.is_empty() {
            let rest = avatar.split_off(avatar.len().min(BUNDLE));
            let mut content = std::mem::replace(&mut avatar, rest);
            let packet = match content.len() {
                1 => content.remove(0),
                // Time tag 1: "immediately" (OSC 1.0).
                _ => OscPacket::Bundle(rosc::OscBundle { timetag: (0, 1).into(), content }),
            };
            self.goes(vrchat, &packet);
        }
    }

    fn goes(&mut self, to: SocketAddr, packet: &OscPacket) {
        let Ok(bytes) = rosc::encoder::encode(packet) else { return };
        if to.ip().is_loopback() {
            let _ = self.here.send_to(&bytes, to);
            return;
        }
        if !self.devices.contains_key(&to) {
            let Ok(socket) = route_sender(Some(to)) else { return };
            self.devices.insert(to, socket);
        }
        if self.devices.get(&to).is_some_and(|s| s.send(&bytes).is_err()) {
            // The network changed: another socket at the next message.
            self.devices.remove(&to);
        }
    }
}

/// `value` as it travels.
fn as_osc(value: &OscValue) -> OscType {
    match value {
        OscValue::Bool(b) => OscType::Bool(*b),
        OscValue::Int(i) => OscType::Int(*i),
        OscValue::Float(f) => OscType::Float(*f),
        OscValue::Text(t) => OscType::String(t.clone()),
    }
}

impl Running {
    pub(crate) fn start(world: Arc<dyn World>) -> std::io::Result<Running> {
        let (jobs, work) = sync_channel(QUEUE);
        let shared = Arc::new(Shared {
            world,
            began: Instant::now(),
            engine: Mutex::new(Senders { engine: Engine::default(), here: route_sender(None)?, devices: HashMap::new(), out: Vec::new() }),
            target: Mutex::new((None, None)),
            jobs,
            stop: AtomicBool::new(false),
            sleeps: AtomicU64::new(u64::MAX),
        });
        let mine = shared.clone();
        let worker = std::thread::Builder::new().name("osc-routes".into()).spawn(move || mine.work(&work))?;
        Ok(Running { shared, ears: HashMap::new(), worker: Some(worker) })
    }

    /// Which ports it listens on.
    pub(crate) fn ports(&self) -> Vec<u16> {
        self.ears.keys().copied().collect()
    }

    /// Lets go of the ports not in `keep` (with whether other devices are heard there).
    pub(crate) fn keep_ports(&mut self, keep: &HashMap<u16, bool>) {
        self.ears.retain(|port, ear| keep.get(port) == Some(&ear.others));
    }

    /// Listens on `port`, unless it does.
    pub(crate) fn open(&mut self, port: u16, others: bool) -> std::io::Result<()> {
        if self.ears.contains_key(&port) {
            return Ok(());
        }
        let socket = route_listener(port, others)?;
        let stop = Arc::new(AtomicBool::new(false));
        let (shared, stopped) = (self.shared.clone(), stop.clone());
        let thread = std::thread::Builder::new().name("osc-route-port".into()).spawn(move || shared.listen(port, &socket, &stopped))?;
        self.ears.insert(port, Ear { stop, others, at: SocketAddr::from((Ipv4Addr::LOCALHOST, port)), thread: Some(thread) });
        Ok(())
    }

    /// The routes from now on; what is to hear the avatar for them, none when none does.
    pub(crate) fn run(&self, routes: &[Route], here: &Here) -> Option<Tap> {
        *self.shared.target.locked() = (None, None);
        {
            let mut s = self.shared.engine.locked();
            let now = self.shared.now();
            s.engine.run(routes, here, now);
            s.devices.clear();
        }
        let _ = self.shared.jobs.try_send(Job::Look);
        let takes: Vec<Glob> = routes.iter().filter(|r| r.from == From::Avatar).map(|r| Glob::new(&r.pattern())).collect();
        (!takes.is_empty()).then(|| Tap { takes, jobs: self.shared.jobs.clone() })
    }

    /// Whether the values are kept for show.
    pub(crate) fn watch(&self, watched: bool) {
        self.shared.engine.locked().engine.watched = watched;
    }

    pub(crate) fn live(&self) -> Vec<Live> {
        let s = self.shared.engine.locked();
        s.engine.live(self.shared.now())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.ears.clear();
        self.shared.stop.store(true, Ordering::Release);
        let _ = self.shared.jobs.try_send(Job::Look);
        // The worker itself may be the one that ends it (its last route went in a circle): it leaves once back.
        if let Some(worker) = self.worker.take().filter(|w| w.thread().id() != std::thread::current().id()) {
            let _ = worker.join();
        }
    }
}
