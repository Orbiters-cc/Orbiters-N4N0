//! OSC in flows (batch 1239): a message that starts one, a value it checks, and a message it sends. The ports are the OSC routes'
//! ([`crate::routes`]): one of them is opened once, however many flows and routes hear it, and none while nothing asks for it.

use super::{filled, marked, number, Cause, Check, Engine, Flow, Goes, Made, More, Run, Start, Step, Wrong, ONE, OWN_PARAMETERS, STILL_S};
use crate::automations::{Person, Why};
use crate::routes::{near, Glob};
use crate::senses::Feel;
use orbiters_core::osc::PARAMETERS_PREFIX;
use orbiters_i18n::{tr, tr_ctx};
use rosc::OscType;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

/// The longest address, the longest text and the most values of a message a flow sends.
pub const ADDRESS_MOST: usize = 200;
pub const WORDS_MOST: usize = 200;
pub const VALUES_MOST: usize = 10;
/// The blank of a text that holds what came.
pub const VALUE: &str = "{value}"; // i18n: not shown (written by the page's buttons)
/// The addresses whose last values are kept, all places together; those heard first stay.
const KEPT_MOST: usize = 1_000;
/// The values of a message kept, and of a text.
const VALUES_KEPT: usize = 16;

/// Whom a message comes from. A port is kept as a [`Person`] is: its number, and what the person calls the program that sends there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "place", rename_all = "snake_case")]
pub enum Ear {
    /// VRChat: the avatar worn.
    Avatar,
    /// Programs that send to a port of this computer; `others`: those of the network's other devices too.
    Port { port: Person, others: bool },
}

/// Whom one is sent to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "place", rename_all = "snake_case")]
pub enum Mouth {
    Avatar,
    /// A program: `9010` on this computer, `192.168.1.20:9010` on another device of its network; and what the person calls it.
    Program { program: Person },
}

/// What a message must say.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "says", rename_all = "snake_case")]
pub enum Heard {
    /// Anything: each message, a stream of them once.
    Any,
    /// Its first value, a number.
    Number { is: Goes },
    /// Its first value is this text.
    Text { text: String },
}

/// A value of a message; decimal ones in thousandths ([`ONE`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "as", rename_all = "snake_case")]
pub enum Arg {
    OnOff { to: bool },
    Whole { to: i32 },
    Decimal { to: i64 },
    Text { to: String },
    /// Only sent: what came with what started the flow, as it came.
    Came,
}

impl Arg {
    /// None: of a kind no flow does anything with.
    pub fn of(value: &OscType) -> Option<Arg> {
        let decimal = |n: f64| n.is_finite().then(|| Arg::Decimal { to: (n * ONE as f64).round() as i64 });
        match value {
            OscType::Bool(to) => Some(Arg::OnOff { to: *to }),
            OscType::Int(to) => Some(Arg::Whole { to: *to }),
            OscType::Long(to) => i32::try_from(*to).ok().map(|to| Arg::Whole { to }),
            OscType::Float(n) => decimal(f64::from(*n)),
            OscType::Double(n) => decimal(*n),
            OscType::String(text) => Some(Arg::Text { to: text.chars().take(WORDS_MOST).collect() }),
            OscType::Char(c) => Some(Arg::Text { to: c.to_string() }),
            _ => None,
        }
    }

    fn osc(&self) -> Option<OscType> {
        Some(match self {
            Arg::OnOff { to } => OscType::Bool(*to),
            Arg::Whole { to } => OscType::Int(*to),
            Arg::Decimal { to } => OscType::Float((*to as f64 / ONE as f64) as f32),
            Arg::Text { to } => OscType::String(to.clone()),
            Arg::Came => return None,
        })
    }

    /// In thousandths; none: a text.
    pub fn number(&self) -> Option<i64> {
        match self {
            Arg::OnOff { to } => Some(i64::from(*to) * ONE),
            Arg::Whole { to } => Some(i64::from(*to) * ONE),
            Arg::Decimal { to } => Some(*to),
            Arg::Text { .. } | Arg::Came => None,
        }
    }

    pub fn says(&self) -> String {
        match self {
            Arg::OnOff { to: true } => tr_ctx("osc value", "on").into(),
            Arg::OnOff { to: false } => tr_ctx("osc value", "off").into(),
            Arg::Whole { to } => to.to_string(),
            Arg::Decimal { to } => number(*to),
            Arg::Text { to } => to.clone(),
            Arg::Came => tr("what came").into(),
        }
    }
}

/// What came with what started `run`.
fn came(run: &Run) -> Vec<Arg> {
    match &run.cause {
        Cause::Osc { values, .. } => values.clone(),
        Cause::Parameter { to, .. } | Cause::Midi { to, .. } => vec![if to % ONE == 0 { Arg::Whole { to: i32::try_from(to / ONE).unwrap_or(i32::MAX) } } else { Arg::Decimal { to: *to } }],
        Cause::Feels { feel: Feel::Level { .. }, value: Some(n) } => vec![Arg::Whole { to: i32::try_from(*n).unwrap_or(i32::MAX) }],
        _ => Vec::new(),
    }
}

/// [`VALUE`] for this run.
pub(super) fn value_of(run: &Run) -> String {
    came(run).first().map_or_else(|| "?".into(), Arg::says)
}

/// `values` as they are sent by `run`: [`Arg::Came`] is all that came, [`VALUE`] in a text its first. None: nothing came with what
/// started it.
pub fn sends(values: &[Arg], run: &Run) -> Option<Vec<OscType>> {
    let came = came(run);
    let mut out = Vec::new();
    for v in values {
        match v {
            Arg::Came if came.is_empty() => return None,
            Arg::Came => out.extend(came.iter().filter_map(Arg::osc)),
            Arg::Text { to } => out.push(OscType::String(filled(to, &[(VALUE, value_of(run))]))),
            v => out.extend(v.osc()),
        }
    }
    Some(out)
}

fn port_of(id: &str) -> Option<u16> {
    id.trim().parse().ok().filter(|p| *p > 0)
}

/// Where a program is, of what the person wrote: `9010`, `192.168.1.20:9010`. None: nowhere a flow sends to.
pub fn program_at(id: &str) -> Option<SocketAddr> {
    if let Some(port) = port_of(id) {
        return Some((Ipv4Addr::LOCALHOST, port).into());
    }
    let at: SocketAddr = id.trim().parse().ok()?;
    let IpAddr::V4(ip) = at.ip() else { return None };
    (at.port() > 0 && (ip.is_loopback() || near(ip))).then_some(at)
}

fn program_name(p: &Person) -> String {
    match (p.name.trim(), p.id.trim()) {
        ("", "") => "…".into(),
        ("", id) => match port_of(id) {
            Some(port) => tr!("port {port}", port = port),
            None => id.into(),
        },
        (name, _) => name.into(),
    }
}

impl Ear {
    /// The port it hears; none: VRChat, or no port chosen yet.
    pub fn port(&self) -> Option<u16> {
        match self {
            Ear::Avatar => None,
            Ear::Port { port, .. } => port_of(&port.id),
        }
    }

    pub fn says(&self) -> String {
        match self {
            Ear::Avatar => tr("VRChat").into(),
            Ear::Port { port, .. } => program_name(port),
        }
    }

    fn valid(&self) -> Result<(), Wrong> {
        if *self != Ear::Avatar && self.port().is_none() { Err(tr("Choose a port")) } else { Ok(()) }
    }
}

impl Mouth {
    pub fn says(&self) -> String {
        match self {
            Mouth::Avatar => tr("VRChat").into(),
            Mouth::Program { program } => program_name(program),
        }
    }
}

impl Heard {
    /// Whether it can hold without anything happening, as a check asks.
    fn lasts(&self) -> bool {
        !matches!(self, Heard::Any | Heard::Number { is: Goes::Changes })
    }

    /// The values of a message that is so, to try a flow with.
    pub fn example(&self) -> Vec<Arg> {
        let number = |to: i64| if to % ONE == 0 { Arg::Whole { to: i32::try_from(to / ONE).unwrap_or(i32::MAX) } } else { Arg::Decimal { to } };
        vec![match self {
            Heard::Text { text } => Arg::Text { to: text.clone() },
            Heard::Number { is: Goes::Off } => number(0),
            Heard::Number { is: Goes::Equal { to } } => number(*to),
            Heard::Number { is: Goes::Above { than } } => number(than + ONE),
            Heard::Number { is: Goes::Below { than } } => number(than - ONE),
            _ => number(ONE),
        }]
    }

    fn valid(&self) -> Result<(), Wrong> {
        match self {
            Heard::Text { text } if text.trim().is_empty() => Err(tr("Write the words to look for")),
            Heard::Text { text } if text.chars().count() > WORDS_MOST => Err(tr("That text is too long")),
            _ => Ok(()),
        }
    }

    fn is(&self, value: Option<&Arg>) -> bool {
        match (self, value) {
            (Heard::Any, _) => true,
            (Heard::Number { is }, Some(v)) => v.number().is_some_and(|n| is.held(n)),
            (Heard::Text { text }, Some(Arg::Text { to })) => to.trim() == text.trim(),
            _ => false,
        }
    }
}

/// An address one message has; with `any`, `*` may stand for a part of it.
fn address_ok(address: &str, any: bool) -> Result<(), Wrong> {
    let own = address.strip_prefix(PARAMETERS_PREFIX).is_some_and(|name| name.starts_with(OWN_PARAMETERS));
    if !address.starts_with('/') || address.len() < 2 || address.len() > ADDRESS_MOST || address.chars().any(|c| c.is_whitespace() || c.is_control()) || own {
        return Err(tr("Write an address, such as /lamp/on"));
    }
    if !any && address.contains('*') {
        return Err(tr("This needs one address, without *"));
    }
    Ok(())
}

pub(super) fn start_says(address: &str, from: &Ear, is: &Heard) -> String {
    let name = marked(named(address));
    match is {
        Heard::Any => tr!("When {address} comes from {place}", address = name, place = marked(&from.says())),
        Heard::Number { is } => is.says(&name),
        Heard::Text { text } => tr!("When {address} says “{words}”", address = name, words = marked(named(text))),
    }
}

pub(super) fn check_says(address: &str, is: &Heard, not: bool) -> String {
    let name = marked(named(address));
    match is {
        Heard::Any | Heard::Number { is: Goes::Changes } => tr!("something came at {address}", address = name),
        Heard::Number { is: Goes::On } if !not => tr!("{address} is on", address = name),
        Heard::Number { is: Goes::Off } if not => tr!("{address} is on", address = name),
        Heard::Number { is: Goes::On | Goes::Off } => tr!("{address} is off", address = name),
        Heard::Number { is: Goes::Equal { to } } if not => tr!("{address} is not {number}", address = name, number = marked(&number(*to))),
        Heard::Number { is: Goes::Equal { to } } => tr!("{address} is {number}", address = name, number = marked(&number(*to))),
        Heard::Number { is: Goes::Above { than } } if not => tr!("{address} is not above {number}", address = name, number = marked(&number(*than))),
        Heard::Number { is: Goes::Above { than } } => tr!("{address} is above {number}", address = name, number = marked(&number(*than))),
        Heard::Number { is: Goes::Below { than } } if not => tr!("{address} is not below {number}", address = name, number = marked(&number(*than))),
        Heard::Number { is: Goes::Below { than } } => tr!("{address} is below {number}", address = name, number = marked(&number(*than))),
        Heard::Text { text } if not => tr!("{address} does not say “{words}”", address = name, words = marked(named(text))),
        Heard::Text { text } => tr!("{address} says “{words}”", address = name, words = marked(named(text))),
    }
}

/// "send /lamp/on 1 to OBS".
pub(super) fn step_says(to: &Mouth, address: &str, values: &[Arg]) -> String {
    let message = std::iter::once(named(address).to_string()).chain(values.iter().map(Arg::says)).collect::<Vec<_>>().join(" ");
    tr!("send {message} to {place}", message = message, place = to.says())
}

fn named(text: &str) -> &str {
    if text.trim().is_empty() { "…" } else { text.trim() }
}

/// What is wrong with the OSC of `flow`.
pub(super) fn valid(flow: &Flow) -> Result<(), Wrong> {
    if let Start::Osc { from, address, is } = &flow.start {
        from.valid()?;
        address_ok(address, true)?;
        is.valid()?;
    }
    for c in flow.checks() {
        if let Check::More(More::Osc { from, address, is, .. }) = c {
            from.valid()?;
            address_ok(address, false)?;
            is.valid()?;
            if !is.lasts() {
                return Err(tr("Choose what the value must be"));
            }
        }
    }
    for s in flow.all_steps() {
        let Step::Osc { to, address, values } = s else { continue };
        address_ok(address, false)?;
        if values.len() > VALUES_MOST {
            return Err(tr("A message holds 10 values at most"));
        }
        if values.iter().any(|v| matches!(v, Arg::Text { to } if to.chars().count() > WORDS_MOST)) {
            return Err(tr("That text is too long"));
        }
        if !flow.start.brings() && values.contains(&Arg::Came) {
            return Err(tr("Nothing comes with what starts this flow"));
        }
        let Mouth::Program { program } = to else { continue };
        let Some(at) = program_at(&program.id) else { return Err(tr("Choose a port, or an address of your network")) };
        if let Start::Osc { from, address: heard, .. } = &flow.start {
            if at.ip().is_loopback() && from.port() == Some(at.port()) && Glob::new(heard).takes(address).is_some() {
                return Err(tr("It would send to itself, again and again: choose another port or address"));
            }
        }
    }
    Ok(())
}

/// Whether `flow` has anything only a program of the seventh kind runs.
pub(super) fn uses(flow: &Flow) -> bool {
    let step = |s: &Step| match s {
        Step::Osc { .. } => true,
        Step::Tell { text } | Step::StatusText { text } | Step::Bio { text } | Step::Answer { text } | Step::AskInvite { text, .. } | Step::Discord { text, .. } => text.contains(VALUE),
        _ => false,
    };
    matches!(flow.start, Start::Osc { .. }) || flow.checks().any(|c| matches!(c, Check::More(More::Osc { .. }))) || flow.all_steps().any(step)
}

/// Whether the last value heard at `address` is so; none was: it cannot be said.
pub(super) fn holds(heard: &HashMap<(Option<u16>, String), Arg>, from: &Ear, address: &str, is: &Heard, not: bool) -> Result<(), Why> {
    match heard.get(&(from.port(), address.to_string())) {
        None => Err(Why::OscUnknown { address: address.into() }),
        Some(v) if is.is(Some(v)) != not => Ok(()),
        Some(v) => Err(Why::Osc { address: address.into(), is: v.says() }),
    }
}

/// What the flows that are on ask the app to hear: a port (none: VRChat), whether from other devices too, and the addresses.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Wants {
    pub port: Option<u16>,
    pub others: bool,
    pub only: String,
}

/// What was heard of an address.
#[derive(Debug)]
struct Kept {
    values: Vec<Arg>,
    /// When something came last, and when it was last another value (Unix seconds).
    at: i64,
    changed: i64,
}

/// What [`Engine`] keeps of OSC.
#[derive(Default)]
pub(super) struct Said {
    wants: Vec<Wants>,
    kept: HashMap<(Option<u16>, String), Kept>,
}

impl Said {
    pub(super) fn is_empty(&self) -> bool {
        self.wants.is_empty()
    }
}

/// What a flow that sends to `address` did.
pub fn made(address: &str) -> Made {
    match address.strip_prefix(PARAMETERS_PREFIX) {
        Some(name) => Made::Parameter(super::plain_name(name).to_string()),
        None => Made::Osc(address.to_string()),
    }
}

impl Engine {
    /// What to hear, for the flows as they are now; what is not asked for any more is forgotten.
    pub fn hears(&mut self, flows: &[Flow], now: i64) -> &[Wants] {
        let mut wants: Vec<Wants> = Vec::new();
        for f in self.on(flows, now) {
            let mut add = |from: &Ear, only: &str| {
                let (port, others) = match from {
                    Ear::Avatar => (None, false),
                    Ear::Port { others, .. } => (from.port(), *others),
                };
                if *from == Ear::Avatar || port.is_some() {
                    wants.push(Wants { port, others, only: only.to_string() });
                }
            };
            if let Start::Osc { from, address, .. } = &f.start {
                add(from, address);
            }
            for c in f.checks() {
                if let Check::More(More::Osc { from, address, .. }) = c {
                    add(from, address);
                }
            }
        }
        wants.sort();
        wants.dedup();
        if wants != self.osc.wants {
            let globs: Vec<(Option<u16>, Glob)> = wants.iter().map(|w| (w.port, Glob::new(&w.only))).collect();
            self.osc.kept.retain(|(port, address), _| globs.iter().any(|(p, g)| p == port && g.takes(address).is_some()));
            self.osc.wants = wants;
        }
        &self.osc.wants
    }

    /// A message came at `port` (none: VRChat said it): the flows it starts.
    pub fn heard(&mut self, flows: &[Flow], port: Option<u16>, address: &str, values: &[OscType], now: i64) -> Vec<Run> {
        let values: Vec<Arg> = values.iter().take(VALUES_KEPT).filter_map(Arg::of).collect();
        let key = (port, address.to_string());
        if self.osc.wants.is_empty() || (self.osc.kept.len() >= KEPT_MOST && !self.osc.kept.contains_key(&key)) {
            return Vec::new();
        }
        let was = self.osc.kept.remove(&key);
        // What an avatar says while it loads is how it is.
        let settles = if was.is_none() { super::FIRST_SAID_S } else { super::LOADS_S };
        let loads = port.is_none() && address.starts_with(PARAMETERS_PREFIX) && self.loaded.is_some_and(|at| (0..settles).contains(&(now - at)));
        let another = was.as_ref().is_none_or(|w| w.values != values);
        let lately = |at: Option<i64>| at.is_some_and(|at| (0..STILL_S).contains(&(now - at)));
        let (streams, turning) = (lately(was.as_ref().map(|w| w.at)), lately(was.as_ref().map(|w| w.changed)));
        let (first, before) = (values.first(), was.as_ref().and_then(|w| w.values.first()));
        let mut runs = Vec::new();
        for f in self.on(flows, now) {
            let Start::Osc { from, address: only, is } = &f.start else { continue };
            if loads || from.port() != port || (port.is_none() && *from != Ear::Avatar) || Glob::new(only).takes(address).is_none() {
                continue;
            }
            let starts = match is {
                Heard::Any => !streams,
                Heard::Number { is: Goes::Changes } => another && was.is_some() && !turning,
                Heard::Number { is } => first.and_then(Arg::number).is_some_and(|n| self.sides.came(f.id, address, *is, before.and_then(Arg::number), n)),
                text @ Heard::Text { .. } => text.is(first) && !text.is(before),
            };
            if starts {
                runs.push(Run::new(f.id, now, Vec::new(), Cause::Osc { address: address.to_string(), values: values.clone() }));
            }
        }
        let changed = was.as_ref().filter(|_| !another).map_or(now, |w| w.changed);
        self.osc.kept.insert(key, Kept { values, at: now, changed });
        if runs.is_empty() { runs } else { self.after(&made(address), runs, now) }
    }

    /// The last value heard at each address `flow` checks.
    pub fn last_heard(&self, flow: &Flow) -> HashMap<(Option<u16>, String), Arg> {
        let asked = flow.checks().filter_map(|c| match c { Check::More(More::Osc { from, address, .. }) => Some((from.port(), address.clone())), _ => None });
        asked.filter_map(|key| Some((key.clone(), self.osc.kept.get(&key)?.values.first()?.clone()))).collect()
    }

    /// Whether something was heard at `address`.
    pub fn knows_osc(&self, port: Option<u16>, address: &str) -> bool {
        self.osc.kept.contains_key(&(port, address.to_string()))
    }

    /// VRChat loaded an avatar: what the one before said holds no more.
    pub(super) fn osc_avatar(&mut self) {
        self.osc.kept.retain(|(port, address), _| port.is_some() || !address.starts_with(PARAMETERS_PREFIX));
    }
}

/// On which side of a limit each flow last saw a number: what trembles around the limit crosses it once.
#[derive(Default)]
pub(super) struct Sides(BTreeMap<(u64, String), (Goes, bool)>);

impl Sides {
    /// Whether going from `was` to `now` is coming to `is`, for `flow`.
    pub(super) fn came(&mut self, flow: u64, of: &str, is: Goes, was: Option<i64>, now: i64) -> bool {
        let limit = match is {
            Goes::Above { than } | Goes::Below { than } => than,
            _ => return is.came(was, now),
        };
        let key = (flow, of.to_string());
        let before = self.0.get(&key).filter(|(g, _)| *g == is).map(|(_, beyond)| *beyond).or(was.map(|w| is.held(w)));
        // A whole number does not tremble.
        let band = if now % ONE == 0 { 0 } else { (limit.abs() / 50).max(ONE / 100) };
        let back = match is {
            Goes::Above { .. } => now <= limit - band,
            _ => now >= limit + band,
        };
        let beyond = is.held(now) || (before == Some(true) && !back);
        self.0.insert(key, (is, beyond));
        beyond && before == Some(false)
    }

    pub(super) fn keep(&mut self, flows: &[Flow]) {
        self.0.retain(|(id, _), _| flows.iter().any(|f| f.id == *id));
    }

    pub(super) fn forget(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
#[path = "osc_tests.rs"]
mod tests;
