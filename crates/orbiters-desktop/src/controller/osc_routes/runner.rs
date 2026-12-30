//! The sockets of the routes that run ([`orbiters_n4n0_core::routes::engine`] says what becomes of each message). Without a route there
//! is no [`Running`]: no socket, no thread. With one: a thread for each port listened to, asleep until something arrives, and one for
//! what comes from the avatar and for what waits, asleep while nothing does. Light universes ([`Door::Lights`]) are heard as ports are,
//! and go out as whole ones; connections are [`super::wires`]', MIDI devices the hub's (`controller/midi.rs`).
//!
//! N4N0's own hearing of VRChat never waits for a route: its thread leaves a copy of what the routes take in a short queue
//! ([`Tap::avatar`]) and goes on; a full queue loses the route's copy, nothing of N4N0's.

use orbiters_core::locks::*;
use super::super::midi;
use super::wires::Wired;
use orbiters_core::osc::{messages_in, no_network_listening, route_listener, route_sender, OscValue, AVATAR_CHANGE};
use orbiters_n4n0_core::routes::engine::{Engine, Live, Out, Source};
use orbiters_n4n0_core::routes::lights::{Desk, Goal, Hears};
use orbiters_n4n0_core::routes::wire::Line;
use orbiters_n4n0_core::routes::{self, From, Glob, Here, How, Place, Reach, Route};
use rosc::{OscMessage, OscPacket, OscType};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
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
    /// What came at `port` (none: VRChat said it) for the automations' ears.
    fn heard(&self, _port: Option<u16>, _came: Vec<OscMessage>) {}
}

/// Where datagrams are waited for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Door {
    Osc(u16),
    Lights(How),
}

/// The ports lights are heard and sent at, Art-Net's and sACN's: the standards', or a test's.
pub(crate) type LightPorts = [u16; 2];

pub(crate) fn light_port(ports: LightPorts, how: How) -> u16 {
    match how {
        How::ArtNet => ports[0],
        How::Sacn => ports[1],
    }
}

enum Job {
    Avatar(Vec<OscMessage>),
    /// Something waits for a time sooner than the thread sleeps to.
    Look,
}

struct Ear {
    stop: Arc<AtomicBool>,
    others: bool,
    /// The groups it is in (sACN's universes, of the network).
    groups: Vec<Ipv4Addr>,
    /// Its thread's too: shared, never copied, or a program started at that moment keeps the port ([`orbiters_core::osc::OscService`]).
    socket: Arc<UdpSocket>,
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
    /// What the automations hear.
    ears: Vec<(Source, From, Glob)>,
    here: UdpSocket,
    devices: HashMap<SocketAddr, UdpSocket>,
    out: Vec<Out>,
    /// What the light universes heard say.
    hears: Hears,
    /// What goes to others, and when it is looked at next.
    desk: Desk,
    lights: Option<u64>,
    ports: LightPorts,
    midi: HashMap<String, Box<dyn midi::Out>>,
    wires: HashMap<Line, Arc<Wired>>,
}

pub(crate) struct Running {
    shared: Arc<Shared>,
    ears: HashMap<Door, Ear>,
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

    fn take(&self, source: &Source, sender: Ipv4Addr, came: &[OscMessage]) {
        let vrchat = self.vrchat(self.now());
        let mut heard: Vec<OscMessage> = Vec::new();
        let due = {
            let mut s = self.engine.locked();
            let now = self.now();
            if !s.ears.is_empty() {
                let ears: Vec<&Glob> = s.ears.iter().filter(|(at, from, _)| at == source && from.hears(sender)).map(|e| &e.2).collect();
                heard.extend(came.iter().filter(|m| ears.iter().any(|g| g.takes(&m.addr).is_some())).cloned());
            }
            let mut out = std::mem::take(&mut s.out);
            s.engine.take(source, sender, came, now, &mut out);
            s.send(&mut out, vrchat);
            s.out = out;
            s.light(now);
            s.engine.due().into_iter().chain(s.lights).min()
        };
        if due.is_some_and(|due| due < self.sleeps.load(Ordering::Acquire)) {
            // A full queue keeps the worker awake, which looks after each job.
            let _ = self.jobs.try_send(Job::Look);
        }
        if !heard.is_empty() {
            self.world.heard(match source { Source::Port(port) => Some(*port), _ => None }, heard);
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
        s.light(now);
        let next = next.into_iter().chain(s.lights.map(|at| at.saturating_sub(now).max(1))).min();
        self.sleeps.store(next.map_or(u64::MAX, |ms| now + ms), Ordering::Release);
        let circled = s.engine.circled();
        // One turned on again may stop again: that is news.
        stopped.retain(|id| circled.contains(id));
        let new: Vec<u64> = circled.into_iter().filter(|id| !stopped.contains(id)).collect();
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
                    self.take(&Source::Avatar, Ipv4Addr::LOCALHOST, &came);
                }
                Ok(Job::Look) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            // Nothing waits: nothing to look through.
            let looks = wait.is_some() || {
                let s = self.engine.locked();
                s.engine.due().is_some() || s.lights.is_some()
            };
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

    fn listen(&self, door: Door, socket: &UdpSocket, stop: &AtomicBool) {
        let mut buf = vec![0u8; 65_536];
        loop {
            let got = socket.recv_from(&mut buf);
            if stop.load(Ordering::Acquire) {
                return;
            }
            match got {
                Ok((n, from)) => {
                    let IpAddr::V4(from) = from.ip() else { continue };
                    match door {
                        Door::Osc(port) => {
                            let came = messages_in(&buf[..n]);
                            if !came.is_empty() {
                                self.take(&Source::Port(port), from, &came);
                            }
                        }
                        Door::Lights(how) => {
                            let now = self.now();
                            let came = self.engine.locked().hears.take(how, from, &buf[..n], now);
                            if let Some((universe, came)) = came.filter(|(_, came)| !came.is_empty()) {
                                self.take(&Source::Lights(how, universe), from, &came);
                            }
                        }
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
            if let Place::Lights { how, universe, to } = o.to {
                if let Some(goal) = self.goal(how, universe, to) {
                    self.desk.write(goal, &o.message);
                }
                continue;
            }
            if let Place::Midi { name } = &o.to {
                let bytes = routes::midi::of_osc(&o.message);
                // One that is gone is seen by the next look at the devices.
                if bytes.is_some_and(|b| self.midi.get(name).is_some_and(|m| !m.say(b))) {
                    self.midi.remove(name);
                }
                continue;
            }
            let packet = OscPacket::Message(o.message);
            match o.to {
                Place::Avatar => avatar.push(packet),
                Place::Port { port } => self.goes(SocketAddr::from((Ipv4Addr::LOCALHOST, port)), &packet),
                Place::Device { ip, port } => self.goes(SocketAddr::from((ip, port)), &packet),
                Place::Wire(w) => {
                    if let (Some(wire), Ok(bytes)) = (self.wires.get(&Line { to: w.to, port: w.port }), rosc::encoder::encode(&packet)) {
                        wire.send(&bytes);
                    }
                }
                Place::Lights { .. } | Place::Midi { .. } => {}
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
        if let Ok(bytes) = rosc::encoder::encode(packet) {
            self.sends(to, &bytes);
        }
    }

    /// Where a universe goes; none: nowhere, in a run that speaks to no network.
    fn goal(&self, how: How, universe: u16, to: Reach) -> Option<Goal> {
        let ip = match to {
            Reach::Here => Ipv4Addr::LOCALHOST,
            Reach::Device(ip) => ip,
            Reach::All if no_network_listening() => return None,
            Reach::All => how.everybody(universe),
        };
        Some(Goal { how, universe, to: SocketAddrV4::new(ip, light_port(self.ports, how)) })
    }

    /// The universes whose time it is.
    fn light(&mut self, now: u64) {
        let mut out = Vec::new();
        self.lights = self.desk.due(now, &mut out).map(|ms| now + ms);
        for (goal, frame) in out {
            self.sends(goal.to.into(), &frame);
        }
    }

    fn sends(&mut self, to: SocketAddr, bytes: &[u8]) {
        if to.ip().is_loopback() {
            let _ = self.here.send_to(bytes, to);
            return;
        }
        if !self.devices.contains_key(&to) {
            let Ok(socket) = route_sender(Some(to)) else { return };
            self.devices.insert(to, socket);
        }
        if self.devices.get(&to).is_some_and(|s| s.send(bytes).is_err()) {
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
    pub(crate) fn start(world: Arc<dyn World>, ports: LightPorts) -> std::io::Result<Running> {
        let (jobs, work) = sync_channel(QUEUE);
        let shared = Arc::new(Shared {
            world,
            began: Instant::now(),
            engine: Mutex::new(Senders {
                engine: Engine::default(),
                here: route_sender(None)?,
                devices: HashMap::new(),
                out: Vec::new(),
                ears: Vec::new(),
                hears: Hears::default(),
                desk: Desk::new(*uuid::Uuid::new_v4().as_bytes()),
                lights: None,
                ports,
                midi: HashMap::new(),
                wires: HashMap::new(),
            }),
            target: Mutex::new((None, None)),
            jobs,
            stop: AtomicBool::new(false),
            sleeps: AtomicU64::new(u64::MAX),
        });
        let mine = shared.clone();
        let worker = std::thread::Builder::new().name("osc-routes".into()).spawn(move || mine.work(&work))?;
        Ok(Running { shared, ears: HashMap::new(), worker: Some(worker) })
    }

    /// Where it listens.
    pub(crate) fn listens(&self, door: Door) -> bool {
        self.ears.contains_key(&door)
    }

    /// Lets go of the doors not in `keep` (with whether other devices are heard there).
    pub(crate) fn keep_doors(&mut self, keep: &HashMap<Door, bool>) {
        self.ears.retain(|door, ear| keep.get(door) == Some(&ear.others));
    }

    /// Listens at `door`, unless it does.
    pub(crate) fn open(&mut self, door: Door, others: bool) -> std::io::Result<()> {
        if self.ears.contains_key(&door) {
            return Ok(());
        }
        let port = match door {
            Door::Osc(port) => port,
            Door::Lights(how) => light_port(self.shared.engine.locked().ports, how),
        };
        let socket = Arc::new(route_listener(port, others)?);
        let stop = Arc::new(AtomicBool::new(false));
        let (shared, stopped, listens) = (self.shared.clone(), stop.clone(), socket.clone());
        let thread = std::thread::Builder::new().name("osc-route-port".into()).spawn(move || shared.listen(door, &listens, &stopped))?;
        self.ears.insert(door, Ear { stop, others, groups: Vec::new(), socket, at: SocketAddr::from((Ipv4Addr::LOCALHOST, port)), thread: Some(thread) });
        Ok(())
    }

    /// sACN speaks to a group for each universe: in those of the universes heard from the network, and in no other.
    fn groups(&mut self, routes: &[Route]) {
        let Some(ear) = self.ears.get_mut(&Door::Lights(How::Sacn)).filter(|e| e.others && !no_network_listening()) else { return };
        let mut wanted: Vec<Ipv4Addr> = routes.iter().filter_map(|r| match r.from { From::Lights { how: How::Sacn, universe, others: true } => Some(How::Sacn.everybody(universe)), _ => None }).collect();
        wanted.sort_unstable();
        wanted.dedup();
        let any = Ipv4Addr::UNSPECIFIED;
        for gone in ear.groups.iter().filter(|g| !wanted.contains(g)) {
            let _ = ear.socket.leave_multicast_v4(gone, &any);
        }
        // One the system refuses is asked for again at the next change.
        wanted.retain(|g| ear.groups.contains(g) || ear.socket.join_multicast_v4(g, &any).is_ok());
        ear.groups = wanted;
    }

    /// Lets go of the connections not in `keep`, and opens those that are new, each with how it speaks and whether other devices may call.
    /// Those that could not be.
    pub(crate) fn wires(&mut self, keep: &HashMap<Line, (bool, bool)>) -> HashMap<Line, std::io::Error> {
        let gone: Vec<Arc<Wired>> = {
            let mut s = self.shared.engine.locked();
            let gone: Vec<Line> = s.wires.iter().filter(|(line, w)| keep.get(line).is_none_or(|(_, others)| *others != w.others())).map(|(l, _)| *l).collect();
            gone.iter().filter_map(|l| s.wires.remove(l)).collect()
        };
        // Outside the lock: a thread of theirs may be waiting for it.
        drop(gone);
        let mut not = HashMap::new();
        for (&line, &(slip, others)) in keep {
            if let Some(wire) = self.shared.engine.locked().wires.get(&line) {
                wire.speaks(slip);
                continue;
            }
            let shared = Arc::downgrade(&self.shared);
            let takes = move |from: Ipv4Addr, packet: &[u8]| {
                let came = messages_in(packet);
                if let Some(shared) = shared.upgrade().filter(|_| !came.is_empty()) {
                    shared.take(&Source::Wire(line), from, &came);
                }
            };
            match Wired::open(line, slip, others, Arc::new(takes)) {
                Ok(wire) => _ = self.shared.engine.locked().wires.insert(line, Arc::new(wire)),
                Err(e) => _ = not.insert(line, e),
            }
        }
        not
    }

    /// The MIDI devices it speaks to: `open` opens one that is not yet. Those that could not be.
    pub(super) fn midi_outs(&self, keep: &[String], open: impl Fn(&str) -> Result<Box<dyn midi::Out>, midi::No>) -> HashMap<String, midi::No> {
        let mut s = self.shared.engine.locked();
        s.midi.retain(|name, _| keep.contains(name));
        let mut not = HashMap::new();
        for name in keep {
            if !s.midi.contains_key(name) {
                match open(name) {
                    Ok(out) => _ = s.midi.insert(name.clone(), out),
                    Err(no) => _ = not.insert(name.clone(), no),
                }
            }
        }
        not
    }

    /// What the hub tells a device's messages to.
    pub(crate) fn midi_tells(&self) -> midi::Tells {
        let shared = Arc::downgrade(&self.shared);
        Arc::new(move |name, message| {
            if let Some(shared) = shared.upgrade() {
                shared.take(&Source::Midi(name.to_string()), Ipv4Addr::LOCALHOST, &routes::midi::as_osc(message));
            }
        })
    }

    /// The routes from now on; what is to hear the avatar for them, none when none does.
    pub(crate) fn run(&mut self, all: &[Route], here: &Here) -> Option<Tap> {
        let (ears, routes): (Vec<Route>, Vec<Route>) = all.iter().cloned().partition(|r| r.id >= routes::EARS);
        let routes = &routes[..];
        self.groups(routes);
        *self.shared.target.locked() = (None, None);
        {
            let mut s = self.shared.engine.locked();
            let now = self.shared.now();
            s.engine.run(routes, here, now);
            s.ears = ears.iter().map(|r| (r.from.source(here), r.from.clone(), Glob::new(&r.pattern()))).collect();
            s.devices.clear();
            s.hears.wants(routes::lights_taken(routes));
            let goals: Vec<Goal> = routes.iter().filter(|r| !r.muted).flat_map(|r| &r.to).filter_map(|t| match t.place.clone().plain(here) { Place::Lights { how, universe, to } => s.goal(how, universe, to), _ => None }).collect();
            s.leaves(&goals);
        }
        let _ = self.shared.jobs.try_send(Job::Look);
        let takes: Vec<Glob> = all.iter().filter(|r| r.from == From::Avatar).map(|r| Glob::new(&r.pattern())).collect();
        (!takes.is_empty()).then(|| Tap { takes, jobs: self.shared.jobs.clone() })
    }

    /// Whether the values are kept for show.
    pub(crate) fn watch(&self, watched: bool) {
        self.shared.engine.locked().engine.watched = watched;
    }

    pub(crate) fn live(&self) -> Vec<Live> {
        let s = self.shared.engine.locked();
        let mut live = s.engine.live(self.shared.now());
        for l in &mut live {
            l.waits = s.engine.lines_of(l.id).into_iter().any(|line| s.wires.get(&line).is_some_and(|w| !w.there()));
        }
        live
    }
}

impl Senders {
    /// Only these universes from now on; the others are said to end.
    fn leaves(&mut self, goals: &[Goal]) {
        let mut out = Vec::new();
        self.desk.keep(goals, &mut out);
        for (goal, frame) in out {
            self.sends(goal.to.into(), &frame);
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.ears.clear();
        self.wires(&HashMap::new());
        self.shared.engine.locked().leaves(&[]);
        self.shared.stop.store(true, Ordering::Release);
        let _ = self.shared.jobs.try_send(Job::Look);
        // The worker itself may be the one that ends it (its last route went in a circle): it leaves once back.
        if let Some(worker) = self.worker.take().filter(|w| w.thread().id() != std::thread::current().id()) {
            let _ = worker.join();
        }
    }
}
