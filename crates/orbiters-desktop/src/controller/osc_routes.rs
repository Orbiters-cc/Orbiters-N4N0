//! The computer's OSC routes (batch 1237): kept in a file of their own, run by the tray service, whoever is signed in. What a route is
//! and does is [`orbiters_n4n0_core::routes`]; the sockets are [`runner`]'s, open only while a route needs them. Here: which routes can
//! run now and why another cannot, the file, and what the window shows and asks ([`crate::osc_routes_view`]).

pub(crate) mod runner;
#[cfg(test)]
mod flows_tests;
#[cfg(test)]
mod tests;
mod wires;

use super::midi::{self, Hub};
use super::{Controller, NoticeKind, Shared};
use crate::osc_routes_view::{holder, Brought, Devices, Saved, Shown, State, Status};
use orbiters_core::locks::*;
use orbiters_i18n::tr;
use orbiters_n4n0_core::flows;
use orbiters_n4n0_core::routes::wire::Line;
use orbiters_n4n0_core::routes::{self, bring, From, Here, How, Place, Reach, Route, Wire, KIND, LONGEST_FIELD, MOST, VRCHAT_SENDS_TO};
use runner::{light_port, Door, LightPorts, Running, Tap};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

pub use crate::osc_routes_view::Command;

/// The largest file of OSCRouter's read.
const LARGEST: u64 = 2 << 20;
/// The values are handed out this often, for this long after a window asked last.
const SHOWN_EVERY: Duration = Duration::from_millis(100);
const WATCHED_FOR: u64 = 3_000;
/// A pad is waited for as long after a window asked last.
const LEARNS_FOR: u64 = 3_000;

/// The file: the routes as they are, those of a newer version among them.
#[derive(Default, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    all_muted: bool,
    /// The number the next route gets.
    #[serde(default)]
    next: u64,
    #[serde(default)]
    routes: Vec<serde_json::Value>,
}

/// A route kept: one this version knows, or a newer one's as it was written.
#[derive(Clone)]
enum Slot {
    Ours(Route),
    Newer(serde_json::Value),
}

impl Slot {
    fn read(value: serde_json::Value) -> Slot {
        match serde_json::from_value::<Route>(value.clone()) {
            Ok(r) if r.kind <= KIND => Slot::Ours(r),
            _ => Slot::Newer(value),
        }
    }

    fn id(&self) -> u64 {
        match self {
            Slot::Ours(r) => r.id,
            Slot::Newer(v) => v["id"].as_u64().unwrap_or(0),
        }
    }
}

/// Who holds which port: what the system says, or a test's.
type HeldBy = Arc<dyn Fn() -> Vec<crate::roster::UdpHeld> + Send + Sync>;

/// The system's list of the datagram ports held, or of the connections'.
struct HeldNow {
    udp: Vec<crate::roster::UdpHeld>,
    tcp: Vec<crate::roster::UdpHeld>,
}

pub(super) struct Runtime {
    /// None in a test that gave none: nothing is kept.
    file: Option<PathBuf>,
    slots: Vec<Slot>,
    /// What the automations hear, as routes that send nothing.
    ears: Vec<Route>,
    all_muted: bool,
    next: u64,
    /// The file is there and could not be read: nothing is written over it before a copy is put aside.
    unread: bool,
    /// The one removed last, and where it was.
    gone: Option<(usize, Slot)>,
    running: Option<Running>,
    /// The routes that run, by number.
    runs: Vec<u64>,
    /// What the ports and addresses were when they were started.
    here: Here,
    states: HashMap<u64, State>,
    held_by: HeldBy,
    held_tcp: HeldBy,
    lights: LightPorts,
    /// The MIDI devices connected when it was looked at last; none: no route asks for one.
    midi: Option<(Vec<String>, Vec<String>)>,
}

pub(super) struct Routes {
    rt: Mutex<Runtime>,
    /// Whether anything runs or waits for a port: nothing is looked at otherwise.
    alive: AtomicBool,
    /// Whether a route takes what the avatar says, and where it goes: held only to be read or replaced.
    ears: AtomicBool,
    tap: Mutex<Option<Arc<Tap>>>,
    watched_until: AtomicU64,
    shows: AtomicBool,
    /// Until when a pad is waited for, and how many moved since the service began.
    learns_until: AtomicU64,
    moved: AtomicU64,
}

impl Routes {
    pub(super) fn new() -> Routes {
        Routes {
            rt: Mutex::new(Runtime {
                file: (!cfg!(test)).then(|| orbiters_core::paths::config_dir().join("osc-routes.json")),
                slots: Vec::new(),
                ears: Vec::new(),
                all_muted: false,
                next: 1,
                unread: false,
                gone: None,
                running: None,
                runs: Vec::new(),
                here: Here::new(),
                states: HashMap::new(),
                held_by: Arc::new(crate::roster::udp_held),
                held_tcp: Arc::new(crate::roster::tcp_held),
                lights: How::ALL.map(How::port),
                midi: None,
            }),
            alive: AtomicBool::new(false),
            ears: AtomicBool::new(false),
            tap: Mutex::new(None),
            watched_until: AtomicU64::new(0),
            shows: AtomicBool::new(false),
            learns_until: AtomicU64::new(0),
            moved: AtomicU64::new(0),
        }
    }
}

/// Where a route waits for datagrams, and whether other devices are heard there.
fn door(r: &Route) -> Option<(Door, bool)> {
    match r.from {
        From::Port { port, others, .. } => Some((Door::Osc(port), others)),
        From::Lights { how, others, .. } => Some((Door::Lights(how), others)),
        _ => None,
    }
}

/// The connections it uses.
fn wires_of(r: &Route) -> Vec<Wire> {
    let from = match r.from { From::Wire(w) => Some(w), _ => None };
    from.into_iter().chain(r.to.iter().filter_map(|t| match t.place { Place::Wire(w) => Some(w), _ => None })).collect()
}

/// The MIDI devices it hears and those it speaks to.
fn midi_of(r: &Route) -> (Option<&String>, Vec<&String>) {
    let from = match &r.from { From::Midi { name } => Some(name), _ => None };
    (from, r.to.iter().filter_map(|t| match &t.place { Place::Midi { name } => Some(name), _ => None }).collect())
}

fn uses_midi(r: &Route) -> bool {
    let (from, to) = midi_of(r);
    from.is_some() || !to.is_empty()
}

/// The routes' side of the app.
struct World(Weak<Controller>);

impl runner::World for World {
    fn vrchat(&self) -> Option<SocketAddr> {
        self.0.upgrade()?.with_osc(|o| o.vrchat_target())?
    }

    fn circled(&self, ids: Vec<u64>) {
        let Some(ctl) = self.0.upgrade() else { return };
        // On a thread of its own: stopping the routes waits for the one that says this.
        let _ = std::thread::Builder::new().name("osc-routes-stop".into()).spawn(move || ctl.osc_routes_circled(&ids));
    }

    fn heard(&self, port: Option<u16>, came: Vec<rosc::OscMessage>) {
        if let Some(ctl) = self.0.upgrade() {
            ctl.flows_heard(port, &came);
        }
    }
}

impl Runtime {
    fn load(&mut self) -> Option<String> {
        let file = self.file.as_ref()?;
        let text = match std::fs::read(file) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(e) => {
                self.unread = true;
                return Some(tr!("Your OSC routes could not be read: {error}", error = e));
            }
        };
        match serde_json::from_slice::<Kept>(&text) {
            Ok(kept) => {
                self.slots = kept.routes.into_iter().map(Slot::read).collect();
                self.all_muted = kept.all_muted;
                self.next = self.slots.iter().map(|s| s.id() + 1).max().unwrap_or(1).max(kept.next);
                None
            }
            Err(_) => {
                self.unread = true;
                Some(tr("Your OSC routes could not be read. The file is kept beside the new one.").into())
            }
        }
    }

    fn save(&mut self) -> Option<String> {
        let file = self.file.as_ref()?;
        if std::mem::take(&mut self.unread) {
            let _ = std::fs::copy(file, file.with_extension("unread.json"));
        }
        let routes = self.slots.iter().filter_map(|s| match s { Slot::Ours(r) => serde_json::to_value(r).ok(), Slot::Newer(v) => Some(v.clone()) }).collect();
        let kept = Kept { all_muted: self.all_muted, next: self.next, routes };
        let written = serde_json::to_vec_pretty(&kept).map_err(std::io::Error::other).and_then(|bytes| {
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            orbiters_core::vr_start::write_whole(file, &bytes)
        });
        written.err().map(|e| tr!("Your OSC routes could not be kept: {error}", error = e))
    }

    fn ours(&self) -> Vec<Route> {
        self.slots.iter().filter_map(|s| match s { Slot::Ours(r) => Some(r.clone()), Slot::Newer(_) => None }).collect()
    }

    fn route(&mut self, id: u64) -> Option<&mut Route> {
        self.slots.iter_mut().find_map(|s| match s { Slot::Ours(r) if r.id == id => Some(r), _ => None })
    }

    /// Who holds `port` where a route would listen, but us.
    fn holder(held: &[crate::roster::UdpHeld], port: u16, others: bool) -> Option<u32> {
        let us = std::process::id();
        held.iter().find(|h| h.port == port && h.pid != us && (others || h.at.is_unspecified() || h.at.is_loopback())).map(|h| h.pid)
    }

    /// Who is in the way at `door`. A lighting program that listens everywhere is not when we listen to this computer alone: each hears
    /// what is sent to it, and nobody has another port to go to.
    fn in_the_way(&self, held: &[crate::roster::UdpHeld], door: Door, others: bool) -> Option<u32> {
        match door {
            Door::Lights(how) if !others => {
                let (port, us) = (light_port(self.lights, how), std::process::id());
                held.iter().find(|h| h.port == port && h.pid != us && h.at.is_loopback()).map(|h| h.pid)
            }
            door => Runtime::holder(held, self.port(door), others),
        }
    }

    fn port(&self, door: Door) -> u16 {
        match door {
            Door::Osc(port) => port,
            Door::Lights(how) => light_port(self.lights, how),
        }
    }

    /// A port nobody holds and no route listens on, from `port` on.
    fn free(&self, held: &[crate::roster::UdpHeld], port: u16) -> Option<u16> {
        let ours: HashSet<u16> = self.ours().iter().flat_map(|r| {
            let from = match r.from { From::Port { port, .. } => Some(port), _ => None };
            from.into_iter().chain(r.to.iter().filter_map(|t| match t.place { Place::Port { port } => Some(port), _ => None }))
        }).collect();
        (port..=u16::MAX).skip(1).take(500).find(|p| ![self.here.vrchat, VRCHAT_SENDS_TO].contains(p) && !ours.contains(p) && self.here.own != Some(*p) && !held.iter().any(|h| h.port == *p) && crate::roster::may_listen(*p))
    }

    fn held(&self, run: &[Route]) -> HeldNow {
        let waits = run.iter().flat_map(wires_of).any(|w| w.to.is_none());
        HeldNow { udp: if run.iter().any(|r| door(r).is_some()) { (self.held_by)() } else { Vec::new() }, tcp: if waits { (self.held_tcp)() } else { Vec::new() } }
    }

    /// Runs what can run of the routes as they are now, and says how each does.
    fn settle(&mut self, here: Here, hub: &Hub, world: impl FnOnce() -> Arc<dyn runner::World>) -> Option<Tap> {
        self.here = here;
        let mut all = self.ours();
        let can = routes::check(&all, &self.here, &self.runs);
        self.states.clear();
        let mut run: Vec<Route> = Vec::new();
        for (r, can) in all.iter_mut().zip(can) {
            match can {
                Err(no) => _ = self.states.insert(r.id, State::Not(no)),
                Ok(()) if r.on => {
                    r.muted |= self.all_muted;
                    run.push(r.clone());
                }
                Ok(()) => {}
            }
        }
        for ear in &self.ears {
            let no = match ear.from { From::Port { port, .. } => routes::listens(port, &self.here), _ => None };
            match no {
                Some(no) => _ = self.states.insert(ear.id, State::Not(no)),
                None => run.push(ear.clone()),
            }
        }
        self.midi = None;
        if run.is_empty() {
            (self.running, self.runs) = (None, Vec::new());
            hub.hear(midi::Who::Routes, None);
            return None;
        }
        if self.running.is_none() {
            match Running::start(world(), self.lights) {
                Ok(running) => self.running = Some(running),
                Err(_) => {
                    self.runs.clear();
                    for r in &run {
                        self.states.insert(r.id, State::Refused { port: 0 });
                    }
                    return None;
                }
            }
        }
        let held = self.held(&run);
        self.opens_wires(&mut run, &held);
        self.opens_midi(&mut run, hub);
        let mut doors: HashMap<Door, bool> = HashMap::new();
        for (door, others) in run.iter().filter_map(door) {
            *doors.entry(door).or_default() |= others;
        }
        if let Some(running) = &mut self.running {
            running.keep_doors(&doors);
        }
        let mut not: HashMap<Door, State> = HashMap::new();
        for (&door, &others) in &doors {
            let port = self.port(door);
            let open = self.running.as_ref().is_some_and(|r| r.listens(door));
            // Asked before it is opened: the system would let us in beside a program that listens on every address, and give us what
            // is its.
            let there = if open { None } else { self.in_the_way(&held.udp, door, others) };
            let free = || match door { Door::Osc(port) => self.free(&held.udp, port), Door::Lights(_) => None };
            let state = match there {
                Some(pid) => Some(State::Taken { port, program: crate::roster::program_name(pid), free: free() }),
                None => match self.running.as_mut().map(|r| r.open(door, others)) {
                    Some(Err(e)) if e.kind() == std::io::ErrorKind::AddrInUse => {
                        // A Mac refuses the lights' port beside a program that listens everywhere, where Windows lets both hear: it is named.
                        let there = if cfg!(target_os = "macos") { Runtime::holder(&held.udp, port, others) } else { None };
                        Some(State::Taken { port, program: there.and_then(crate::roster::program_name), free: match door { Door::Osc(port) => self.free(&held.udp, port), Door::Lights(_) => None } })
                    }
                    Some(Err(_)) => Some(State::Refused { port }),
                    _ => None,
                },
            };
            if let Some(state) = state {
                not.insert(door, state);
            }
        }
        run.retain(|r| {
            let door = door(r).map(|(d, _)| d);
            match door.and_then(|d| not.get(&d)) {
                Some(state) => _ = self.states.insert(r.id, state.clone()),
                None => {
                    // One that runs hears its port; another program that came to it since does not.
                    let beside = door.and_then(|d| Runtime::holder(&held.udp, self.port(d), false)).map(|pid| holder(&crate::roster::program_name(pid)));
                    self.states.insert(r.id, State::Runs { beside });
                    return true;
                }
            }
            false
        });
        self.runs = run.iter().map(|r| r.id).collect();
        if run.is_empty() {
            self.running = None;
        }
        let here = &self.here;
        self.running.as_mut().and_then(|running| running.run(&run, here))
    }

    /// Opens the connections of `run`; those of it that cannot be are taken out, and say so.
    fn opens_wires(&mut self, run: &mut Vec<Route>, held: &HeldNow) {
        let mut keep: HashMap<Line, (bool, bool)> = HashMap::new();
        for w in run.iter().flat_map(wires_of) {
            let line = w.line(&self.here);
            keep.entry(line).or_insert((w.slip, false)).1 |= w.others && line.to.is_none();
        }
        let Some(running) = &mut self.running else { return };
        let mut not: HashMap<Line, State> = HashMap::new();
        for (&line, &(_, others)) in &keep {
            if let Some(pid) = Runtime::holder(&held.tcp, line.port, others).filter(|_| line.to.is_none()) {
                not.insert(line, State::Taken { port: line.port, program: crate::roster::program_name(pid), free: None });
            }
        }
        keep.retain(|line, _| !not.contains_key(line));
        for (line, e) in running.wires(&keep) {
            not.insert(line, if e.kind() == std::io::ErrorKind::AddrInUse { State::Taken { port: line.port, program: None, free: None } } else { State::Refused { port: line.port } });
        }
        run.retain(|r| {
            let state = wires_of(r).into_iter().find_map(|w| not.get(&w.line(&self.here)));
            state.map(|s| self.states.insert(r.id, s.clone())).is_none()
        });
    }

    /// Opens the MIDI devices of `run`; those of it whose device is away are taken out, and say so.
    fn opens_midi(&mut self, run: &mut Vec<Route>, hub: &Hub) {
        let Some(running) = &mut self.running else { return };
        let named = |outs: bool, run: &[Route]| -> std::collections::BTreeSet<String> {
            run.iter().map(midi_of).flat_map(|(from, to)| if outs { to } else { from.into_iter().collect() }).cloned().collect()
        };
        let any = run.iter().any(uses_midi);
        let ins = named(false, run);
        let not_in = hub.hear(midi::Who::Routes, (!ins.is_empty()).then(|| (midi::Which::These(ins), running.midi_tells())));
        let outs: Vec<String> = named(true, run).into_iter().collect();
        let not_out = running.midi_outs(&outs, |name| hub.open_out(name));
        self.midi = any.then(|| hub.devices());
        run.retain(|r| {
            let (from, to) = midi_of(r);
            let away = from.and_then(|n| Some((n, not_in.get(n)?))).or_else(|| to.into_iter().find_map(|n| Some((n, not_out.get(n)?))));
            away.map(|(name, no)| self.states.insert(r.id, State::Device { name: name.clone(), held: *no == midi::No::Held })).is_none()
        });
    }

    /// The ports the automations hear nothing at, and why.
    fn deaf(&self) -> Vec<(u16, State)> {
        let mut out: Vec<(u16, State)> = Vec::new();
        for ear in &self.ears {
            let (From::Port { port, .. }, Some(state)) = (&ear.from, self.states.get(&ear.id)) else { continue };
            if !state.runs() && !out.iter().any(|(p, _)| p == port) {
                out.push((*port, state.clone()));
            }
        }
        out
    }

    fn shown(&self) -> Vec<Shown> {
        self.ours().into_iter().map(|route| Shown { state: self.states.get(&route.id).cloned().unwrap_or_default(), route }).collect()
    }

    fn newer(&self) -> Vec<(u64, String)> {
        self.slots.iter().filter_map(|s| match s { Slot::Newer(v) => Some((s.id(), v["name"].as_str().unwrap_or_default().chars().take(LONGEST_FIELD).collect())), Slot::Ours(_) => None }).collect()
    }

    /// Whether the system is to be looked at from time to time: a port a route listens on or waits for.
    fn looks(&self) -> bool {
        self.running.is_some() || self.states.values().any(|s| matches!(s, State::Taken { .. } | State::Refused { .. } | State::Device { .. }))
    }
}

/// As the person wrote it, without what is around it.
fn tidy(mut r: Route) -> Route {
    r.circled = false;
    r.name = r.name.trim().chars().take(LONGEST_FIELD).collect();
    let line = |s: &str| s.trim().chars().take(routes::engine::LONGEST).collect::<String>();
    r.only = line(&r.only);
    r.to.truncate(20);
    for to in &mut r.to {
        to.path = line(&to.path);
    }
    r.kind = r.needs();
    r
}

impl Controller {
    /// The routes kept are read, and those that are on run.
    pub(super) fn osc_routes_start(self: &Shared) {
        let problem = self.osc_routes.rt.locked().load();
        self.osc_routes_settle(problem);
    }

    fn osc_routes_here(&self, routes: &[Route]) -> Here {
        let osc = self.view().settings.osc.clone();
        let own = self.with_osc(|o| o.osc_port);
        let far = |w: &Wire| w.to.is_some_and(|ip| !ip.is_loopback());
        let away = routes.iter().any(|r| wires_of(r).iter().any(far) || r.to.iter().any(|t| matches!(t.place, Place::Device { .. } | Place::Lights { to: Reach::Device(_), .. })));
        let mine: Vec<Ipv4Addr> = if away { orbiters_core::osc::lan_addresses().into_iter().map(|(_, ip)| ip).collect() } else { Vec::new() };
        Here { vrchat: osc.vrchat_port, own, mine }
    }

    /// Runs them as they are now, and shows it.
    fn osc_routes_settle(self: &Shared, problem: Option<String>) {
        let mut rt = self.osc_routes.rt.locked();
        let here = self.osc_routes_here(&rt.ours());
        let tap = rt.settle(here, &self.midi, || Arc::new(World(Arc::downgrade(self))));
        self.osc_routes.alive.store(rt.looks(), Ordering::Release);
        self.osc_routes.ears.store(tap.is_some(), Ordering::Release);
        *self.osc_routes.tap.locked() = tap.map(Arc::new);
        if let Some(running) = &rt.running {
            running.watch(self.osc_routes.shows.load(Ordering::Acquire));
        }
        let (routes, newer, all_muted, deaf) = (rt.shown(), rt.newer(), rt.all_muted, rt.deaf());
        self.update_if(|s| {
            let now = Status { routes, newer, all_muted, problem, ..s.osc_routes.clone() };
            let changed = s.osc_routes != now || s.automations.deaf != deaf;
            (s.osc_routes, s.automations.deaf) = (now, deaf);
            changed
        });
    }

    /// What the automations hear from now on: the ports are the routes' own, each opened once.
    pub(super) fn osc_routes_ears(self: &Shared, wants: &[flows::osc::Wants]) {
        let from = |w: &flows::osc::Wants| w.port.map_or(From::Avatar, |port| From::Port { port, others: w.others, only: None });
        self.osc_routes.rt.locked().ears = wants.iter().enumerate().map(|(n, w)| routes::ear(n, from(w), &w.only)).collect();
        let problem = self.view().osc_routes.problem.clone();
        self.osc_routes_settle(problem);
    }

    /// Kept, then run.
    fn osc_routes_keep(self: &Shared) {
        let problem = self.osc_routes.rt.locked().save();
        self.osc_routes_settle(problem);
    }

    pub fn osc_routes_command(self: &Shared, command: Command) {
        match command {
            Command::Save { route, token } => {
                let mut r = tidy(*route);
                let id = {
                    let mut rt = self.osc_routes.rt.locked();
                    if r.id == 0 && rt.slots.len() >= MOST {
                        return;
                    }
                    match rt.route(r.id) {
                        Some(kept) => {
                            let id = r.id;
                            *kept = r;
                            id
                        }
                        None => {
                            r.id = rt.next;
                            rt.next += 1;
                            let id = r.id;
                            rt.slots.push(Slot::Ours(r));
                            id
                        }
                    }
                };
                self.osc_routes_keep();
                self.update(|s| s.osc_routes.saved = Some(Saved { token, id }));
            }
            Command::On { id, on } => self.osc_routes_change(id, |r| {
                r.on = on;
                r.circled &= !on;
            }),
            Command::KeepOn(id) => self.osc_routes_change(id, |r| (r.on, r.circled, r.stays_on) = (true, false, true)),
            Command::Mute { id, muted } => self.osc_routes_change(id, |r| r.muted = muted),
            Command::MuteAll(muted) => {
                self.osc_routes.rt.locked().all_muted = muted;
                self.osc_routes_keep();
            }
            Command::Remove(id) => {
                {
                    let mut rt = self.osc_routes.rt.locked();
                    let Some(at) = rt.slots.iter().position(|s| s.id() == id) else { return };
                    let gone = rt.slots.remove(at);
                    rt.gone = Some((at, gone));
                }
                self.osc_routes_keep();
            }
            Command::Back => {
                {
                    let mut rt = self.osc_routes.rt.locked();
                    let Some((at, slot)) = rt.gone.take() else { return };
                    let at = at.min(rt.slots.len());
                    rt.slots.insert(at, slot);
                }
                self.osc_routes_keep();
            }
            Command::Bring(path) => {
                let brought = self.osc_routes_bring(std::path::Path::new(&path));
                self.osc_routes_keep();
                self.update(|s| s.osc_routes.brought = Some(brought));
            }
            Command::BringSeen => self.update(|s| s.osc_routes.brought = None),
            Command::Watch => self.osc_routes_watch(),
            Command::Devices => self.osc_routes_devices(),
            Command::Learn(on) => self.osc_routes_learn(on),
        }
    }

    /// The MIDI devices connected now, for a window that lets one be chosen.
    fn osc_routes_devices(&self) {
        let (ins, outs) = self.midi.devices();
        self.update_if(|s| {
            let moved = s.osc_routes.devices.as_ref().and_then(|d| d.moved.clone());
            let now = Some(Devices { here: midi::HERE, ins, outs, moved });
            let changed = s.osc_routes.devices != now;
            s.osc_routes.devices = now;
            changed
        });
    }

    /// A window waits for a pad, a key or a knob: every device is heard until it says no more, or says nothing for a while.
    fn osc_routes_learn(self: &Shared, on: bool) {
        if !on {
            self.osc_routes.learns_until.store(0, Ordering::Release);
            self.midi.hear(midi::Who::Learns, None);
            return;
        }
        self.osc_routes_devices();
        if self.osc_routes.learns_until.swap(super::unix_ms() + LEARNS_FOR, Ordering::AcqRel) != 0 {
            // One plugged in meanwhile is heard too.
            self.midi.look();
            return;
        }
        let ctl = Arc::downgrade(self);
        let last: Mutex<Option<((String, u8, routes::midi::What), u64)>> = Mutex::new(None);
        let tells: midi::Tells = Arc::new(move |name, message| {
            let (Some(ctl), Some(moved)) = (ctl.upgrade(), routes::midi::read(message)) else { return };
            // A pad let go is the one that was pressed.
            if moved.value == 0 && matches!(moved.what, routes::midi::What::Note(_)) {
                return;
            }
            // A knob turned says so many times a second: once is news.
            {
                let mut last = last.locked();
                let (which, at) = ((name.to_string(), moved.channel, moved.what), super::unix_ms());
                if last.as_ref().is_some_and(|(w, t)| *w == which && at < t + 200) {
                    return;
                }
                *last = Some((which, at));
            }
            let n = ctl.osc_routes.moved.fetch_add(1, Ordering::Relaxed) + 1;
            ctl.update(|s| {
                if let Some(d) = &mut s.osc_routes.devices {
                    d.moved = Some((name.to_string(), moved, n));
                }
            });
        });
        self.midi.hear(midi::Who::Learns, Some((midi::Which::All, tells)));
        // A window that went without a word.
        let ctl = Arc::downgrade(self);
        let _ = std::thread::Builder::new().name("midi-learn".into()).spawn(move || loop {
            std::thread::sleep(Duration::from_millis(500));
            let Some(ctl) = ctl.upgrade() else { return };
            let until = ctl.osc_routes.learns_until.load(Ordering::Acquire);
            if until == 0 || super::unix_ms() > until || ctl.quitting.load(Ordering::Acquire) {
                if ctl.osc_routes.learns_until.swap(0, Ordering::AcqRel) != 0 {
                    ctl.midi.hear(midi::Who::Learns, None);
                }
                return;
            }
        });
    }

    fn osc_routes_change(self: &Shared, id: u64, f: impl FnOnce(&mut Route)) {
        match self.osc_routes.rt.locked().route(id) {
            Some(r) => f(r),
            None => return,
        }
        self.osc_routes_keep();
    }

    fn osc_routes_bring(&self, path: &std::path::Path) -> Brought {
        let not = |problem: String| Brought { problem: Some(problem), ..Brought::default() };
        let text = match std::fs::metadata(path).and_then(|m| if m.len() > LARGEST { Ok(None) } else { std::fs::read(path).map(Some) }) {
            Ok(Some(text)) => String::from_utf8_lossy(&text).into_owned(),
            Ok(None) => String::new(),
            Err(e) => return not(tr!("The file could not be read: {error}", error = e)),
        };
        let (ins, outs) = self.midi.devices();
        let mut rt = self.osc_routes.rt.locked();
        let room = MOST.saturating_sub(rt.slots.len());
        let Some(read) = bring::read(&text, rt.next, room, &bring::Devices { ins, outs }) else {
            return not(tr("This is not a file of OSCRouter’s routes").into());
        };
        rt.next += read.routes.len() as u64;
        let added = read.routes.len();
        rt.slots.extend(read.routes.into_iter().map(Slot::Ours));
        Brought { added, left: read.left, closed: read.closed, problem: None }
    }

    /// These went in a circle: off until the person turns them on again, and said.
    fn osc_routes_circled(self: &Shared, ids: &[u64]) {
        let mut names = Vec::new();
        {
            let mut rt = self.osc_routes.rt.locked();
            for &id in ids {
                if let Some(r) = rt.route(id).filter(|r| r.on && r.stops_itself()) {
                    (r.on, r.circled) = (false, true);
                    names.push(r.title());
                }
            }
        }
        if names.is_empty() {
            return;
        }
        self.osc_routes_keep();
        for name in names {
            let why = tr!("“{name}” was turned off: another program sends its messages straight back, in a circle.", name = name);
            self.notify(NoticeKind::Warning, format!("{why} {}", tr("You can keep it on in Automation, under OSC.")));
        }
    }

    /// Every three seconds (`watchers`): a port let go is taken, one another program came to is said, and the routes follow VRChat's
    /// port and N4N0's own when those change. Nothing without a route that needs it.
    pub(super) fn osc_routes_look(self: &Shared) {
        if !self.osc_routes.alive.load(Ordering::Acquire) || self.quitting.load(Ordering::Acquire) {
            return;
        }
        let changed = {
            let rt = self.osc_routes.rt.locked();
            let ours = rt.ours();
            if rt.here != self.osc_routes_here(&ours) {
                true
            } else {
                let on: Vec<&Route> = ours.iter().chain(&rt.ears).filter(|r| r.on && !matches!(rt.states.get(&r.id), None | Some(State::Not(_)))).collect();
                let held = rt.held(&on.iter().map(|r| (*r).clone()).collect::<Vec<_>>());
                // A MIDI device came or went.
                let midi = on.iter().any(|r| uses_midi(r)) && {
                    rt.midi.as_ref() != Some(&self.midi.devices()) || on.iter().any(|r| matches!(rt.states.get(&r.id), Some(State::Device { held: true, .. })))
                };
                midi || on.iter().any(|r| {
                    let door = door(r);
                    let waits = || wires_of(r).into_iter().filter(|w| w.to.is_none()).any(|w| Runtime::holder(&held.tcp, w.port, w.others).is_some());
                    match rt.states.get(&r.id) {
                        Some(State::Runs { beside }) => door.is_some_and(|(d, _)| beside.is_some() != Runtime::holder(&held.udp, rt.port(d), false).is_some()),
                        Some(State::Taken { .. }) => door.is_none_or(|(d, others)| rt.in_the_way(&held.udp, d, others).is_none()) && !waits(),
                        Some(State::Refused { .. }) => true,
                        _ => false,
                    }
                })
            }
        };
        if changed {
            let problem = self.view().osc_routes.problem.clone();
            self.osc_routes_settle(problem);
        }
    }

    /// What VRChat just said, before N4N0 keeps it (`on_osc_events`).
    pub(super) fn osc_routes_hear(&self, said: &[(String, Vec<orbiters_core::osc::OscValue>)]) {
        if !self.osc_routes.ears.load(Ordering::Acquire) {
            return;
        }
        let tap = self.osc_routes.tap.locked().clone();
        if let Some(tap) = tap {
            tap.avatar(said);
        }
    }

    /// The routes are on show: their values are handed out at the screen's pace until nobody asks any more.
    fn osc_routes_watch(self: &Shared) {
        self.osc_routes.watched_until.store(super::unix_ms() + WATCHED_FOR, Ordering::Release);
        if self.osc_routes.rt.locked().running.is_none() || self.osc_routes.shows.swap(true, Ordering::AcqRel) {
            return;
        }
        let ctl = Arc::downgrade(self);
        let shows = std::thread::Builder::new().name("osc-routes-show".into()).spawn(move || {
            loop {
                let Some(ctl) = ctl.upgrade() else { return };
                let on = ctl.osc_routes.watched_until.load(Ordering::Acquire) > super::unix_ms() && !ctl.quitting.load(Ordering::Acquire);
                let live = {
                    let rt = ctl.osc_routes.rt.locked();
                    if !on {
                        ctl.osc_routes.shows.store(false, Ordering::Release);
                    }
                    rt.running.as_ref().map(|r| {
                        r.watch(on);
                        r.live()
                    })
                };
                let stops = !on || live.is_none();
                let live = if on { live.unwrap_or_default() } else { Vec::new() };
                ctl.update_if(|s| {
                    let changed = s.osc_routes_live != live;
                    s.osc_routes_live = live;
                    changed
                });
                if stops {
                    ctl.osc_routes.shows.store(false, Ordering::Release);
                    return;
                }
                drop(ctl);
                std::thread::sleep(SHOWN_EVERY);
            }
        });
        if shows.is_err() {
            self.osc_routes.shows.store(false, Ordering::Release);
        }
    }

    /// Quitting: the ports are let go.
    pub(super) fn osc_routes_end(&self) {
        self.midi.end();
        let running = self.osc_routes.rt.locked().running.take();
        self.osc_routes.tap.locked().take();
        self.osc_routes.ears.store(false, Ordering::Release);
        self.osc_routes.alive.store(false, Ordering::Release);
        drop(running);
    }
}
