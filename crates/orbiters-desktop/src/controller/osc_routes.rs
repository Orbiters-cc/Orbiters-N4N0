//! The computer's OSC routes (batch 1237): kept in a file of their own, run by the tray service, whoever is signed in. What a route is
//! and does is [`orbiters_n4n0_core::routes`]; the sockets are [`runner`]'s, open only while a route needs them. Here: which routes can
//! run now and why another cannot, the file, and what the window shows and asks ([`crate::osc_routes_view`]).

pub(crate) mod runner;
#[cfg(test)]
mod tests;

use super::{Controller, NoticeKind, Shared};
use crate::osc_routes_view::{holder, Brought, Saved, Shown, State, Status};
use orbiters_core::locks::*;
use orbiters_i18n::tr;
use orbiters_n4n0_core::routes::{self, bring, From, Here, Place, Route, KIND, LONGEST_FIELD, MOST, VRCHAT_SENDS_TO};
use runner::{Running, Tap};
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

pub(super) struct Runtime {
    /// None in a test that gave none: nothing is kept.
    file: Option<PathBuf>,
    slots: Vec<Slot>,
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
}

impl Routes {
    pub(super) fn new() -> Routes {
        Routes {
            rt: Mutex::new(Runtime {
                file: (!cfg!(test)).then(|| orbiters_core::paths::config_dir().join("osc-routes.json")),
                slots: Vec::new(),
                all_muted: false,
                next: 1,
                unread: false,
                gone: None,
                running: None,
                runs: Vec::new(),
                here: Here::new(),
                states: HashMap::new(),
                held_by: Arc::new(crate::roster::udp_held),
            }),
            alive: AtomicBool::new(false),
            ears: AtomicBool::new(false),
            tap: Mutex::new(None),
            watched_until: AtomicU64::new(0),
            shows: AtomicBool::new(false),
        }
    }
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

    /// A port nobody holds and no route listens on, from `port` on.
    fn free(&self, held: &[crate::roster::UdpHeld], port: u16) -> Option<u16> {
        let ours: HashSet<u16> = self.ours().iter().flat_map(|r| {
            let from = match r.from { From::Port { port, .. } => Some(port), From::Avatar => None };
            from.into_iter().chain(r.to.iter().filter_map(|t| match t.place { Place::Port { port } => Some(port), _ => None }))
        }).collect();
        (port..=u16::MAX).skip(1).take(500).find(|p| ![self.here.vrchat, VRCHAT_SENDS_TO].contains(p) && !ours.contains(p) && self.here.own != Some(*p) && !held.iter().any(|h| h.port == *p))
    }

    /// Runs what can run of the routes as they are now, and says how each does.
    fn settle(&mut self, here: Here, world: impl FnOnce() -> Arc<dyn runner::World>) -> Option<Tap> {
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
        let mut ports: HashMap<u16, bool> = HashMap::new();
        for r in &run {
            if let From::Port { port, others, .. } = r.from {
                *ports.entry(port).or_default() |= others;
            }
        }
        if run.is_empty() {
            (self.running, self.runs) = (None, Vec::new());
            return None;
        }
        if self.running.is_none() {
            match Running::start(world()) {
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
        if let Some(running) = &mut self.running {
            running.keep_ports(&ports);
        }
        let held = if ports.is_empty() { Vec::new() } else { (self.held_by)() };
        let mut not: HashMap<u16, State> = HashMap::new();
        for (&port, &others) in &ports {
            let open = self.running.as_ref().is_some_and(|r| r.ports().contains(&port));
            // Asked before it is opened: the system would let us in beside a program that listens on every address, and give us what
            // is its.
            let there = if open { None } else { Runtime::holder(&held, port, others) };
            let taken = |program| State::Taken { port, program, free: self.free(&held, port) };
            let state = match there {
                Some(pid) => Some(taken(crate::roster::program_name(pid))),
                None => match self.running.as_mut().map(|r| r.open(port, others)) {
                    Some(Err(e)) if e.kind() == std::io::ErrorKind::AddrInUse => Some(State::Taken { port, program: None, free: self.free(&held, port) }),
                    Some(Err(_)) => Some(State::Refused { port }),
                    _ => None,
                },
            };
            if let Some(state) = state {
                not.insert(port, state);
            }
        }
        run.retain(|r| {
            let port = match r.from { From::Port { port, .. } => Some(port), From::Avatar => None };
            match port.and_then(|p| not.get(&p)) {
                Some(state) => _ = self.states.insert(r.id, state.clone()),
                None => {
                    // One that runs hears its port; another program that came to it since does not.
                    let beside = port.and_then(|p| Runtime::holder(&held, p, false)).map(|pid| holder(&crate::roster::program_name(pid)));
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
        self.running.as_ref().and_then(|running| running.run(&run, &self.here))
    }

    fn shown(&self) -> Vec<Shown> {
        self.ours().into_iter().map(|route| Shown { state: self.states.get(&route.id).cloned().unwrap_or_default(), route }).collect()
    }

    fn newer(&self) -> Vec<(u64, String)> {
        self.slots.iter().filter_map(|s| match s { Slot::Newer(v) => Some((s.id(), v["name"].as_str().unwrap_or_default().chars().take(LONGEST_FIELD).collect())), Slot::Ours(_) => None }).collect()
    }

    /// Whether the system is to be looked at from time to time: a port a route listens on or waits for.
    fn looks(&self) -> bool {
        self.running.is_some() || self.states.values().any(|s| matches!(s, State::Taken { .. } | State::Refused { .. }))
    }
}

/// As the person wrote it, without what is around it.
fn tidy(mut r: Route) -> Route {
    r.kind = KIND;
    r.circled = false;
    r.name = r.name.trim().chars().take(LONGEST_FIELD).collect();
    let line = |s: &str| s.trim().chars().take(routes::engine::LONGEST).collect::<String>();
    r.only = line(&r.only);
    r.to.truncate(20);
    for to in &mut r.to {
        to.path = line(&to.path);
    }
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
        let away = routes.iter().any(|r| r.to.iter().any(|t| matches!(t.place, Place::Device { .. })));
        let mine: Vec<Ipv4Addr> = if away { orbiters_core::osc::lan_addresses().into_iter().map(|(_, ip)| ip).collect() } else { Vec::new() };
        Here { vrchat: osc.vrchat_port, own, mine }
    }

    /// Runs them as they are now, and shows it.
    fn osc_routes_settle(self: &Shared, problem: Option<String>) {
        let mut rt = self.osc_routes.rt.locked();
        let here = self.osc_routes_here(&rt.ours());
        let tap = rt.settle(here, || Arc::new(World(Arc::downgrade(self))));
        self.osc_routes.alive.store(rt.looks(), Ordering::Release);
        self.osc_routes.ears.store(tap.is_some(), Ordering::Release);
        *self.osc_routes.tap.locked() = tap.map(Arc::new);
        if let Some(running) = &rt.running {
            running.watch(self.osc_routes.shows.load(Ordering::Acquire));
        }
        let (routes, newer, all_muted) = (rt.shown(), rt.newer(), rt.all_muted);
        self.update_if(|s| {
            let now = Status { routes, newer, all_muted, problem, ..s.osc_routes.clone() };
            let changed = s.osc_routes != now;
            s.osc_routes = now;
            changed
        });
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
        }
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
        let mut rt = self.osc_routes.rt.locked();
        let room = MOST.saturating_sub(rt.slots.len());
        let Some(read) = bring::read(&text, rt.next, room) else {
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
                if let Some(r) = rt.route(id).filter(|r| r.on) {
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
            self.notify(NoticeKind::Warning, tr!("“{name}” was turned off: another program sends its messages straight back, in a circle.", name = name));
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
                let port = |id: &u64| ours.iter().find(|r| r.id == *id).and_then(|r| match r.from { From::Port { port, others, .. } => Some((port, others)), From::Avatar => None });
                let waits: Vec<(u64, &State)> = rt.states.iter().filter(|(id, _)| port(id).is_some()).map(|(id, s)| (*id, s)).collect();
                let held = if waits.is_empty() { Vec::new() } else { (rt.held_by)() };
                waits.iter().any(|(id, state)| {
                    let Some((port, others)) = port(id) else { return false };
                    match state {
                        State::Runs { beside } => beside.is_some() != Runtime::holder(&held, port, false).is_some(),
                        State::Taken { .. } => Runtime::holder(&held, port, others).is_none(),
                        State::Refused { .. } => true,
                        State::Off | State::Not(_) => false,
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
        let running = self.osc_routes.rt.locked().running.take();
        self.osc_routes.tap.locked().take();
        self.osc_routes.ears.store(false, Ordering::Release);
        self.osc_routes.alive.store(false, Ordering::Release);
        drop(running);
    }
}
