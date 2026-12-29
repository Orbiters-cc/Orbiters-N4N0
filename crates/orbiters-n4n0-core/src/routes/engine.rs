//! What the running routes make of each message, without a socket or a clock of its own: the app hands what arrived and when, and
//! sends what comes out ([`Engine::take`], [`Engine::late`]).
//!
//! **Bounds.** Whatever is connected, one address is sent to one place at most [`TO_VRCHAT`] times a second (VRChat reads once a
//! frame) or [`TO_OTHERS`], after a burst, and one route sends [`ROUTE`] messages a second; what is over waits, the newest value of each address
//! taking the place of the one that waited, and goes [`Engine::late`]. A value VRChat was just given is given again only after [`AGAIN`].
//!
//! **Circles through another program** (it sends back what it gets, or two do between them). In one, what arrives at an address is what
//! was just sent to one certain other, again and again. A value that never changes looks the same, so it is tried: one address of the route is kept back
//! a moment. Messages with a cause of their own keep arriving; a circle falls silent, and starts anew when the value goes at last. Three times in a row, and
//! the route is stopped ([`Engine::circled`]). A value that changes is not what was just sent, so it is not tried; one that changes during a
//! try goes at once.
//!
//! **Routes that are never stopped** ([`Route::stops_itself`]): one the person keeps on, and one that takes what the avatar says. A program
//! that writes back to VRChat what it was told does so without us too, and VRChat's frames are the pace of it. Nothing of theirs is tried.
//! What repeats what was just sent, [`ECHOES`] times in a row and still the same value, goes only every [`REPEATS`] from then on: a circle
//! that turns as fast as two programs answer costs next to nothing, and a value that changes goes at once.

use super::{lights, midi, wire, As, Change, From, Glob, How, Place, Route, To};
use orbiters_core::osc::PARAMETERS_PREFIX;
use rosc::{OscMessage, OscType};
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::net::Ipv4Addr;

/// Messages a second and at once: to one address of VRChat's, to one of another program's, and of a route in all.
pub const TO_VRCHAT: Pace = Pace { a_second: 200, at_once: 40 };
pub const TO_OTHERS: Pace = Pace { a_second: 1_000, at_once: 200 };
pub const ROUTE: Pace = Pace { a_second: 10_000, at_once: 4_000 };
/// The same value to the same avatar parameter: not again before this, ms.
pub const AGAIN: u64 = 1_000;
/// The longest address sent or taken.
pub const LONGEST: usize = 512;
/// Addresses followed at most, of a route and of all places together.
const FOLLOWED: usize = 1_024;
const PLACES: usize = 8_192;
/// An address with nothing new for this long makes room for another, ms.
const FORGOTTEN: u64 = 5_000;

/// How long after a value was sent it is known again as the same one, ms.
const ECHO: u64 = 1_000;
/// So many in a row are tried; more of them when they are not all one value, which is then late by the time of the try.
const ECHOES: u32 = 30;
const ECHOES_THAT_CHANGE: u32 = 150;
/// In a route that is never stopped, what repeats itself so goes no sooner than this after the last, ms.
pub const REPEATS: u64 = 100;
/// How long a try keeps an address back: at least, at most, and in times between two messages; what is on its way when it begins says nothing.
const TRY: [u64; 2] = [250, 1_500];
const TRY_TIMES: u64 = 6;
const ON_ITS_WAY: u64 = 100;
/// After a try that found a cause of its own, the next is no sooner than this, doubling up to the longest, ms.
const NEXT_TRY: [u64; 2] = [10_000, 600_000];
/// A circle starts anew at once when the value goes.
const ANEW: u64 = 1_000;
const PROOFS: u8 = 3;

/// Addresses shown of a route.
pub const SHOWN: usize = 40;

#[derive(Clone, Copy, Debug)]
pub struct Pace {
    a_second: u32,
    at_once: u32,
}

/// What a pace has left.
#[derive(Clone, Copy, Debug)]
struct Left {
    n: f64,
    at: u64,
}

impl Left {
    fn full(pace: Pace, now: u64) -> Left {
        Left { n: f64::from(pace.at_once), at: now }
    }

    fn refill(&mut self, pace: Pace, now: u64) {
        self.n = (self.n + now.saturating_sub(self.at) as f64 * f64::from(pace.a_second) / 1_000.0).min(f64::from(pace.at_once));
        self.at = self.at.max(now);
    }

    fn take(&mut self, pace: Pace, now: u64) -> bool {
        self.refill(pace, now);
        let has = self.n >= 1.0;
        if has {
            self.n -= 1.0;
        }
        has
    }
}

/// Where a message arrived.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Avatar,
    Port(u16),
    Midi(String),
    Lights(How, u16),
    Wire(wire::Line),
}

/// A message to send now.
#[derive(Clone, Debug, PartialEq)]
pub struct Out {
    pub to: Place,
    pub message: OscMessage,
}

/// A route on show.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Live {
    pub id: u64,
    /// Messages taken since it runs, and in the last second.
    pub count: u64,
    pub rate: u32,
    /// The addresses heard lately, in the order they came first, and how many more there are.
    pub values: Vec<Value>,
    pub more: usize,
    /// A connection of its is not there yet (the app's word: the engine knows no sockets).
    #[serde(default)]
    pub waits: bool,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Value {
    pub address: String,
    pub came: String,
    /// Where it went last and as what; empty: nowhere yet.
    pub to: String,
    pub went: String,
}

/// An address as a destination writes it.
#[derive(Clone, Debug)]
enum Piece {
    Text(String),
    /// What the nth `*` stood for.
    Star(usize),
    /// `%1`: the first part of the address that came; past them, the values.
    Part(usize),
}

#[derive(Clone, Debug)]
pub struct Template {
    /// None: as it came.
    path: Option<Vec<Piece>>,
    values: Option<Vec<Piece>>,
}

fn pieces(text: &str, star: &mut usize) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    let put = |out: &mut Vec<Piece>, c: char| match out.last_mut() {
        Some(Piece::Text(t)) => t.push(c),
        _ => out.push(Piece::Text(c.into())),
    };
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '*' => {
                out.push(Piece::Star(*star));
                *star += 1;
            }
            // `%%1` is `%1` as it is.
            '%' if chars.peek() == Some(&'%') => {
                chars.next();
                put(&mut out, '%');
            }
            '%' if chars.peek().is_some_and(char::is_ascii_digit) => {
                let mut n = 0usize;
                while let Some(d) = chars.next_if(char::is_ascii_digit) {
                    n = n.saturating_mul(10).saturating_add(d as usize - '0' as usize);
                }
                out.push(Piece::Part(n));
            }
            c => put(&mut out, c),
        }
    }
    out
}

impl Template {
    pub fn new(to: &To) -> Template {
        let Some(text) = Route::sends(to) else { return Template { path: None, values: None } };
        let (path, values) = match text.split_once('=') {
            Some((p, v)) => (p.to_string(), Some(v.to_string())),
            None => (text, None),
        };
        let mut star = 0;
        let path = Some(pieces(&path, &mut star));
        Template { path, values: values.map(|v| pieces(&v, &mut star)) }
    }

    fn fill(pieces: &[Piece], stars: &[&str], came: &OscMessage) -> Option<String> {
        let mut out = String::new();
        for p in pieces {
            match p {
                Piece::Text(t) => out.push_str(t),
                Piece::Star(n) => out.push_str(stars.get(*n)?),
                Piece::Part(n) => {
                    let parts = || came.addr.split('/').filter(|p| !p.is_empty());
                    let n = n.checked_sub(1)?;
                    match parts().nth(n) {
                        Some(part) => out.push_str(part),
                        None => out.push_str(&shown_one(came.args.get(n - parts().count())?)),
                    }
                }
            }
            if out.len() > LONGEST {
                return None;
            }
        }
        Some(out)
    }

    /// The address and, when it names them, the values; none: it asks for a part this message has not.
    fn of(&self, stars: &[&str], came: &OscMessage) -> Option<(String, Option<Vec<OscType>>)> {
        let path = match &self.path {
            None => came.addr.clone(),
            Some(p) => Template::fill(p, stars, came)?,
        };
        let values = match &self.values {
            None => None,
            Some(v) => Some(Template::fill(v, stars, came)?.split(',').map(str::trim).filter(|v| !v.is_empty()).map(value_of).collect()),
        };
        Some((path, values))
    }
}

/// `1` a whole number, `0.5` a decimal one, else a text.
fn value_of(text: &str) -> OscType {
    if let Ok(n) = text.parse::<i32>() {
        return OscType::Int(n);
    }
    match text.parse::<f32>() {
        Ok(f) if f.is_finite() => OscType::Float(f),
        _ => OscType::String(text.into()),
    }
}

fn as_number(arg: &OscType) -> Option<f64> {
    Some(match arg {
        OscType::Float(f) => f64::from(*f),
        OscType::Double(d) => *d,
        OscType::Int(i) => f64::from(*i),
        OscType::Long(l) => *l as f64,
        OscType::Bool(b) => f64::from(u8::from(*b)),
        _ => return None,
    })
    .filter(|n| n.is_finite())
}

/// `arg` changed; none: what is asked of it cannot be done with it (a text scaled).
pub fn changed(change: &Change, arg: &OscType) -> Option<OscType> {
    let sums = change.scale.is_some() || change.least.is_some() || change.most.is_some();
    if !sums && change.send_as == As::Same {
        return Some(arg.clone());
    }
    let came = as_number(arg)?;
    let mut n = came;
    if let Some(s) = change.scale {
        let [a, b] = s.from.map(f64::from);
        let [c, d] = s.to.map(f64::from);
        n = if (b - a).abs() < 1e-9 { c } else { c + (n - a) / (b - a) * (d - c) };
    }
    if let Some(least) = change.least {
        n = n.max(f64::from(least));
    }
    if let Some(most) = change.most {
        n = n.min(f64::from(most));
    }
    let whole = |n: f64| OscType::Int(n.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32);
    let out = match change.send_as {
        As::Decimal => OscType::Float(n as f32),
        As::Whole => whole(n),
        As::OnOff => OscType::Bool(n > 0.5),
        As::Same if n == came => arg.clone(),
        // A whole number stays one where each of its steps is at least one there, and is a decimal one all along its range otherwise.
        As::Same => match arg {
            OscType::Int(_) | OscType::Long(_) if change.scale.is_none_or(keeps_whole) && (change.scale.is_some() || n.fract() == 0.0) => whole(n),
            OscType::Double(_) => OscType::Double(n),
            _ => OscType::Float(n as f32),
        },
    };
    match out {
        OscType::Float(f) if !f.is_finite() => None,
        out => Some(out),
    }
}

fn keeps_whole(s: super::Scale) -> bool {
    let wide = |[a, b]: [f32; 2]| (b - a).abs();
    s.to.iter().all(|n| n.fract() == 0.0) && wide(s.to) >= wide(s.from)
}

fn shown_one(arg: &OscType) -> String {
    match arg {
        OscType::Float(f) => super::number(*f),
        OscType::Double(d) => super::number(*d as f32),
        OscType::Int(i) => i.to_string(),
        OscType::Long(l) => l.to_string(),
        OscType::Bool(b) => i32::from(*b).to_string(),
        OscType::String(s) => s.chars().take(80).collect(),
        OscType::Char(c) => c.to_string(),
        _ => "…".into(), // i18n: not shown in words
    }
}

/// A message's values as its line shows them.
fn shown(args: &[OscType]) -> String {
    let mut out = args.iter().take(4).map(shown_one).collect::<Vec<_>>().join("  ");
    if args.len() > 4 {
        out.push_str("  …");
    }
    out
}

fn hashed(args: &[OscType]) -> u64 {
    let mut h = DefaultHasher::new();
    for a in args {
        match a {
            // A program may send back another kind of number.
            OscType::Int(_) | OscType::Long(_) | OscType::Float(_) | OscType::Double(_) | OscType::Bool(_) => (as_number(a).unwrap_or(0.0) as f32).to_bits().hash(&mut h),
            OscType::String(s) => s.hash(&mut h),
            OscType::Blob(b) => b.hash(&mut h),
            other => std::mem::discriminant(other).hash(&mut h),
        }
    }
    h.finish()
}

/// What is known of one address of one place.
struct Gate {
    left: Left,
    /// Sent last, and when; to VRChat, or said by it.
    last: Option<(Vec<OscType>, u64)>,
    waits: Option<Waits>,
    used: u64,
}

struct Waits {
    args: Vec<OscType>,
    /// The route it is of.
    id: u64,
    /// It goes no sooner.
    from: u64,
}

struct Try {
    began: u64,
    until: u64,
    /// The newest value kept back.
    kept: Option<OscMessage>,
    /// What was tried is one value: another is of a cause of its own.
    one: bool,
}

/// An address a route takes.
struct Heard {
    first: u64,
    /// Messages in a row that said what had just been sent to the one address `of`, since when, and the last one.
    of: Option<u64>,
    echoes: u32,
    since: u64,
    at: u64,
    /// The last value, and whether they were all that one.
    value: u64,
    one: bool,
    trying: Option<Try>,
    /// The next try no sooner than this, and how long to wait after it.
    next: u64,
    wait: u64,
    proofs: u8,
    /// A try that found silence ended then.
    silent: Option<u64>,
    live: Value,
}

struct Line {
    id: u64,
    route: Route,
    /// Where what it takes arrives.
    source: Source,
    glob: Glob,
    to: Vec<(Place, Template)>,
    left: Left,
    /// Sent last to each address, for "only when it changes".
    last: HashMap<(Place, String), Vec<OscType>>,
    heard: HashMap<String, Heard>,
    count: u64,
    second: (u64, u32, u32),
    circled: bool,
}

#[derive(Default)]
pub struct Engine {
    lines: Vec<Line>,
    gates: HashMap<(Place, String), Gate>,
    /// What was sent last to each address and when; and the address each value went to last. By hash.
    said: HashMap<u64, (u64, u64)>,
    sent: HashMap<u64, (u64, u64)>,
    /// Addresses that wait, so that nothing is looked through when nothing does.
    waiting: HashSet<(Place, String)>,
    trying: usize,
    /// When to look again at what waits, at the latest ([`Engine::due`]).
    due: Option<u64>,
    /// Whether someone looks: values are kept for show only then.
    pub watched: bool,
}

impl Engine {
    /// The routes that run from now on ([`super::check`] found each able to). One that is as it was keeps what it knows.
    pub fn run(&mut self, routes: &[Route], here: &super::Here, now: u64) {
        let mut before: HashMap<u64, Line> = std::mem::take(&mut self.lines).into_iter().map(|l| (l.id, l)).collect();
        let mut as_it_was: HashSet<u64> = HashSet::new();
        for r in routes {
            let glob = Glob::new(&r.pattern());
            let to = r.to.iter().map(|t| (t.place.clone().plain(here), Template::new(t))).collect();
            let source = r.from.source(here);
            let kept = before.remove(&r.id).filter(|l| l.route.from == r.from && l.source == source && l.glob == glob && !l.circled);
            if kept.as_ref().is_some_and(|l| l.route == *r) {
                as_it_was.insert(r.id);
            }
            let line = match kept {
                Some(l) => Line { route: r.clone(), to, ..l },
                None => Line {
                    id: r.id,
                    route: r.clone(),
                    source,
                    glob,
                    to,
                    left: Left::full(ROUTE, now),
                    last: HashMap::new(),
                    heard: HashMap::new(),
                    count: 0,
                    second: (now, 0, 0),
                    circled: false,
                },
            };
            self.lines.push(line);
        }
        for key in std::mem::take(&mut self.waiting) {
            if let Some(g) = self.gates.get_mut(&key) {
                g.waits.take_if(|w| !as_it_was.contains(&w.id));
                if g.waits.is_some() {
                    self.waiting.insert(key);
                }
            }
        }
        self.count_tries();
        self.due = (self.trying > 0 || !self.waiting.is_empty()).then_some(now);
    }

    /// When [`Engine::late`] is to be asked, by the clock of the messages; none: nothing waits.
    pub fn due(&self) -> Option<u64> {
        self.due
    }

    fn by(&mut self, at: u64) {
        self.due = Some(self.due.map_or(at, |d| d.min(at)));
    }

    fn count_tries(&mut self) {
        self.trying = self.lines.iter().map(|l| l.heard.values().filter(|h| h.trying.is_some()).count()).sum();
    }

    /// Whether a route that runs takes this address of the avatar's.
    pub fn takes_avatar(&self, address: &str) -> bool {
        self.lines.iter().any(|l| !l.circled && l.route.from == From::Avatar && l.glob.takes(address).is_some())
    }

    /// VRChat loaded another avatar: nothing it was given holds.
    pub fn avatar_changed(&mut self) {
        for ((place, _), g) in &mut self.gates {
            if *place == Place::Avatar {
                g.last = None;
            }
        }
        for l in &mut self.lines {
            l.last.retain(|(place, _), _| *place != Place::Avatar);
        }
    }

    /// What arrived at `source` from `sender`; what is to be sent for it is added to `out`.
    pub fn take(&mut self, source: &Source, sender: Ipv4Addr, came: &[OscMessage], now: u64, out: &mut Vec<Out>) {
        for m in came {
            if m.addr.len() > LONGEST || !m.addr.starts_with('/') {
                continue;
            }
            if *source == Source::Avatar {
                if let Some(g) = self.gates.get_mut(&(Place::Avatar, m.addr.clone())) {
                    g.last = Some((m.args.clone(), now));
                }
            }
            let value = hashed(&m.args);
            for i in 0..self.lines.len() {
                self.line(i, source, sender, m, value, now, out);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn line(&mut self, i: usize, source: &Source, sender: Ipv4Addr, m: &OscMessage, value: u64, now: u64, out: &mut Vec<Out>) {
        let l = &mut self.lines[i];
        if l.source != *source || l.circled || !l.route.from.hears(sender) {
            return;
        }
        let Some(stars) = l.glob.takes(&m.addr) else { return };
        l.count += 1;
        if now.saturating_sub(l.second.0) >= 1_000 {
            // A second with nothing in between is none.
            l.second = (now, 0, if now - l.second.0 < 2_000 { l.second.1 } else { 0 });
        }
        l.second.1 += 1;
        if l.heard.len() >= FOLLOWED && !l.heard.contains_key(&m.addr) {
            l.heard.retain(|_, h| now.saturating_sub(h.at) < FORGOTTEN || h.trying.is_some());
        }
        let first = l.count;
        let mut repeats = false;
        if l.heard.len() < FOLLOWED || l.heard.contains_key(&m.addr) {
            let h = l.heard.entry(m.addr.clone()).or_insert_with(|| Heard {
                first,
                of: None,
                echoes: 0,
                since: now,
                at: now,
                value,
                one: true,
                trying: None,
                next: 0,
                wait: NEXT_TRY[0],
                proofs: 0,
                silent: None,
                live: Value::default(),
            });
            h.at = now;
            let another = std::mem::replace(&mut h.value, value) != value;
            if self.watched {
                h.live.came = shown(&m.args);
            }
            if let Some(t) = &mut h.trying {
                t.kept = Some(m.clone());
                if now < t.began + ON_ITS_WAY && !(t.one && another) {
                    return;
                }
                // It has a cause of its own.
                (h.proofs, h.silent, h.echoes, h.trying) = (0, None, 0, None);
                h.next = now + h.wait;
                h.wait = (h.wait * 2).min(NEXT_TRY[1]);
                self.trying -= 1;
            }
            let lately = |at: u64| now.saturating_sub(at) < ECHO;
            if h.of.and_then(|of| self.said.get(&of)).is_some_and(|(v, at)| *v == value && lately(*at)) {
                h.echoes = h.echoes.saturating_add(1);
                h.one &= !another;
            } else {
                h.of = self.sent.get(&value).filter(|(_, at)| lately(*at)).map(|(of, _)| *of);
                (h.echoes, h.since, h.one) = (u32::from(h.of.is_some()), now, true);
                if h.of.is_none() {
                    (h.silent, h.proofs) = (None, 0);
                }
            }
            let stops = l.route.stops_itself();
            repeats = !stops && h.one && h.echoes >= ECHOES;
            // Falls silent when kept back and is there again as soon as it goes: tried again at once.
            let anew = h.silent.is_some_and(|at| now.saturating_sub(at) < ANEW) && h.echoes >= 5;
            if stops && !l.route.muted && (anew || (h.echoes >= if h.one { ECHOES } else { ECHOES_THAT_CHANGE } && now >= h.next)) {
                let between = now.saturating_sub(h.since) / u64::from(h.echoes.max(2) - 1);
                let long = ON_ITS_WAY + (between * TRY_TIMES).clamp(TRY[0], TRY[1]);
                h.trying = Some(Try { began: now, until: now + long, kept: Some(m.clone()), one: h.one });
                self.trying += 1;
                self.by(now + long);
                return;
            }
        }
        let stars: Vec<String> = stars.into_iter().map(str::to_string).collect();
        self.send(i, &stars, m, repeats, now, out);
    }

    /// Sends `m` where route `i` says; `repeats`: it says what was just sent, again and again.
    fn send(&mut self, i: usize, stars: &[String], m: &OscMessage, repeats: bool, now: u64, out: &mut Vec<Out>) {
        let stars: Vec<&str> = stars.iter().map(String::as_str).collect();
        for n in 0..self.lines[i].to.len() {
            let l = &mut self.lines[i];
            let (place, template) = &l.to[n];
            let place = place.clone();
            let Some((mut addr, values)) = template.of(&stars, m) else { continue };
            if addr.len() < 2 || !addr.starts_with('/') || addr.contains('*') {
                continue;
            }
            let mut args = values.unwrap_or_else(|| m.args.clone());
            if !l.route.change.none() {
                match args.first().map(|a| changed(&l.route.change, a)) {
                    Some(Some(first)) => args[0] = first,
                    Some(None) => continue,
                    None => {}
                }
            }
            // As the other side can hold it, so that what it says back is known again as the same.
            match &place {
                Place::Midi { .. } => {
                    let Some(bytes) = midi::of_osc(&OscMessage { addr: addr.clone(), args }) else { continue };
                    let mut said = midi::as_osc(bytes);
                    let OscMessage { addr: a, args: v } = said.swap_remove(if addr == midi::RAW { said.len() - 1 } else { 0 });
                    (addr, args) = (a, v);
                }
                Place::Lights { universe, .. } => {
                    let Some(channel) = lights::channel(&addr) else { continue };
                    addr = lights::address(*universe, channel);
                    args = args.iter().filter_map(lights::byte).map(|b| OscType::Int(i32::from(b))).collect();
                }
                _ => {}
            }
            // VRChat reads no such number.
            if place == Place::Avatar && args.iter().any(|a| matches!(a, OscType::Float(f) if !f.is_finite())) {
                continue;
            }
            if self.watched {
                if let Some(h) = l.heard.get_mut(&m.addr) {
                    (h.live.to, h.live.went) = (addr.clone(), shown(&args));
                }
            }
            let key = (place, addr);
            if l.route.change.changed {
                if l.last.get(&key) == Some(&args) {
                    continue;
                }
                if l.last.len() >= PLACES {
                    l.last.clear();
                }
                l.last.insert(key.clone(), args.clone());
            }
            if l.route.muted {
                continue;
            }
            let id = l.id;
            self.gate(i, id, key, args, repeats, now, out);
        }
    }

    /// Sends now, or keeps the newest for later.
    #[allow(clippy::too_many_arguments)]
    fn gate(&mut self, i: usize, id: u64, key: (Place, String), args: Vec<OscType>, repeats: bool, now: u64, out: &mut Vec<Out>) {
        if self.gates.len() >= PLACES && !self.gates.contains_key(&key) {
            self.gates.retain(|_, g| g.waits.is_some() || now.saturating_sub(g.used) < FORGOTTEN);
            if self.gates.len() >= PLACES {
                return;
            }
        }
        let pace = pace(&key.0);
        let g = self.gates.entry(key.clone()).or_insert_with(|| Gate { left: Left::full(pace, now), last: None, waits: None, used: now });
        g.used = now;
        let parameter = key.0 == Place::Avatar && key.1.starts_with(PARAMETERS_PREFIX);
        let again = if parameter { AGAIN } else if repeats { REPEATS } else { 0 };
        let same = matches!(&g.last, Some((last, at)) if *last == args && now.saturating_sub(*at) < again);
        if same || !self.lines[i].left.take(ROUTE, now) || !g.left.take(pace, now) {
            let at = match &g.last {
                Some((_, at)) if same => at + again,
                _ => now + wait_for(pace),
            };
            // (What a parameter has may change meanwhile: `late` looks again.)
            g.waits = Some(Waits { args, id, from: if same && !parameter { at } else { 0 } });
            self.waiting.insert(key);
            self.by(at);
            return;
        }
        // The one that waited is older.
        if g.waits.take().is_some() {
            self.waiting.remove(&key);
        }
        self.goes(key, args, now, out);
    }

    fn goes(&mut self, key: (Place, String), args: Vec<OscType>, now: u64, out: &mut Vec<Out>) {
        for all in [&mut self.sent, &mut self.said] {
            if all.len() >= PLACES {
                all.retain(|_, (_, at)| now.saturating_sub(*at) < ECHO);
                if all.len() >= PLACES {
                    all.clear();
                }
            }
        }
        let mut h = DefaultHasher::new();
        key.hash(&mut h);
        let (of, value) = (h.finish(), hashed(&args));
        self.sent.insert(value, (of, now));
        self.said.insert(of, (value, now));
        if let Some(g) = self.gates.get_mut(&key) {
            g.last = Some((args.clone(), now));
        }
        out.push(Out { to: key.0, message: OscMessage { addr: key.1, args } });
    }

    /// What waited and may go now, added to `out`; when to look again (ms from now), none while nothing waits.
    pub fn late(&mut self, now: u64, out: &mut Vec<Out>) -> Option<u64> {
        if self.trying > 0 {
            self.tries(now, out);
        }
        let mut next: Option<u64> = None;
        let mut soon = |ms: u64| next = Some(next.map_or(ms, |n| n.min(ms)).max(1));
        for key in self.waiting.iter().cloned().collect::<Vec<_>>() {
            let pace = pace(&key.0);
            let Some(g) = self.gates.get_mut(&key) else {
                self.waiting.remove(&key);
                continue;
            };
            let Some(Waits { args, id, from }) = &g.waits else {
                self.waiting.remove(&key);
                continue;
            };
            let same = key.0 == Place::Avatar && key.1.starts_with(PARAMETERS_PREFIX);
            if let Some((_, at)) = g.last.as_ref().filter(|(last, at)| same && last == args && now.saturating_sub(*at) < AGAIN) {
                soon(AGAIN - (now - at));
                continue;
            }
            if now < *from {
                soon(from - now);
                continue;
            }
            let Some(line) = self.lines.iter_mut().find(|l| l.id == *id && !l.circled && !l.route.muted) else {
                g.waits = None;
                self.waiting.remove(&key);
                continue;
            };
            if !line.left.take(ROUTE, now) || !g.left.take(pace, now) {
                soon(wait_for(pace));
                continue;
            }
            let args = g.waits.take().map(|w| w.args).unwrap_or_default();
            self.waiting.remove(&key);
            self.goes(key, args, now, out);
        }
        if self.trying > 0 {
            for t in self.lines.iter().flat_map(|l| l.heard.values()).filter_map(|h| h.trying.as_ref()) {
                soon(t.until.saturating_sub(now));
            }
        }
        // Many that wait are looked through less often.
        let next = next.map(|ms| ms.max(self.waiting.len() as u64 / 200));
        self.due = next.map(|ms| now + ms);
        next
    }

    /// The tries whose time is over: what was kept back goes; a circle found three times stops its route.
    fn tries(&mut self, now: u64, out: &mut Vec<Out>) {
        let mut go: Vec<(usize, OscMessage)> = Vec::new();
        for (i, l) in self.lines.iter_mut().enumerate() {
            let stops = l.route.stops_itself();
            for h in l.heard.values_mut() {
                // The person keeps the route on since: what was kept back goes, and proves nothing.
                if !stops {
                    if let Some(m) = h.trying.take().and_then(|t| t.kept) {
                        go.push((i, m));
                    }
                    (h.proofs, h.silent) = (0, None);
                    continue;
                }
                let Some(t) = h.trying.take_if(|t| now >= t.until) else { continue };
                h.echoes = 0;
                h.proofs += 1;
                h.silent = Some(now);
                l.circled |= h.proofs >= PROOFS;
                if let Some(m) = t.kept.filter(|_| !l.circled) {
                    go.push((i, m));
                }
            }
        }
        for (i, m) in go {
            let stars: Option<Vec<String>> = self.lines[i].glob.takes(&m.addr).map(|s| s.into_iter().map(str::to_string).collect());
            if let Some(stars) = stars {
                self.send(i, &stars, &m, false, now, out);
            }
        }
        self.count_tries();
    }

    /// The routes that went in a circle and send nothing any more.
    pub fn circled(&self) -> Vec<u64> {
        self.lines.iter().filter(|l| l.circled).map(|l| l.id).collect()
    }

    /// The connections a route uses.
    pub fn lines_of(&self, id: u64) -> Vec<wire::Line> {
        let Some(l) = self.lines.iter().find(|l| l.id == id) else { return Vec::new() };
        let from = match l.source { Source::Wire(line) => Some(line), _ => None };
        from.into_iter().chain(l.to.iter().filter_map(|(p, _)| match p { Place::Wire(w) => Some(wire::Line { to: w.to, port: w.port }), _ => None })).collect()
    }

    /// How each route does, for show.
    pub fn live(&self, now: u64) -> Vec<Live> {
        self.lines
            .iter()
            .map(|l| {
                let (began, n, before) = l.second;
                let rate = match now.saturating_sub(began) {
                    0..1_000 => before.max(n),
                    1_000..2_000 => n,
                    _ => 0,
                };
                let mut all: Vec<(&String, &Heard)> = l.heard.iter().filter(|(_, h)| !h.live.came.is_empty()).collect();
                all.sort_by_key(|(_, h)| h.first);
                let values = all.iter().take(SHOWN).map(|(a, h)| Value { address: a.to_string(), ..h.live.clone() }).collect();
                Live { id: l.id, count: l.count, rate, values, more: all.len().saturating_sub(SHOWN), waits: false }
            })
            .collect()
    }
}

/// Until one more fits, ms.
fn wait_for(pace: Pace) -> u64 {
    1_000 / u64::from(pace.a_second) + 1
}

fn pace(place: &Place) -> Pace {
    if *place == Place::Avatar { TO_VRCHAT } else { TO_OTHERS }
}
