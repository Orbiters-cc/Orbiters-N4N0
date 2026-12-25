//! OSC routes (batch 1237, Enzo: "Include all the features from … OSC Router"): what arrives at one place of this computer, the avatar
//! worn or a port, sent on to others, under another name, scaled, or only when it changes. A route belongs to the computer, not to an
//! account. Here is what a route is, what it makes of a message ([`engine`]), which ones cannot run together ([`check`]) and the
//! reading of an OSCRouter file ([`bring`]); the sockets are the app's (`controller/osc_routes.rs`).
//!
//! No loop. Two routes, or one, that would bring a message back to where it came from never run together: that is seen before
//! anything is sent ([`check`]). A loop closed by another program (it sends back what it is sent) cannot be seen so; the engine finds
//! it by keeping one message back for a moment, and bounds what any loop can send meanwhile ([`engine`]).

use orbiters_core::osc::{PARAMETERS_PREFIX, VRCHAT_OSC_PORT};
use orbiters_i18n::{tr, tr_n};
use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;

pub mod bring;
pub mod engine;
mod glob;
#[cfg(test)]
mod tests;

pub use glob::Glob;

/// The kind of route this program knows; one of a higher number was made by a newer one: kept, shown and not run.
pub const KIND: u32 = 1;
/// Routes kept at most.
pub const MOST: usize = 200;
/// Where VRChat sends unless told otherwise: a route that listens there hears the avatar.
pub const VRCHAT_SENDS_TO: u16 = 9001;
/// The longest name kept.
pub const LONGEST_FIELD: usize = 60;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Route {
    #[serde(default)]
    pub kind: u32,
    pub id: u64,
    /// As the person calls it; empty: [`Route::title`] says what it does.
    #[serde(default)]
    pub name: String,
    pub on: bool,
    /// It listens and shows, and sends nothing.
    #[serde(default)]
    pub muted: bool,
    /// It went in a circle and turned itself off: said until the person turns it on again.
    #[serde(default)]
    pub circled: bool,
    pub from: From,
    /// Which messages: an address, `*` standing for anything; empty: all.
    #[serde(default)]
    pub only: String,
    #[serde(default)]
    pub change: Change,
    pub to: Vec<To>,
}

/// Where a route's messages come from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum From {
    /// VRChat: the avatar worn.
    Avatar,
    /// Programs that send to `port`: those of this computer, and with `others` those of other devices too. `only`: just that device.
    Port {
        port: u16,
        #[serde(default)]
        others: bool,
        #[serde(default)]
        only: Option<Ipv4Addr>,
    },
}

/// Where they go, and under which address.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct To {
    pub place: Place,
    /// Empty: as it came. `*` is what the same `*` of [`Route::only`] stood for; `%1` the first part of the address it came with, and
    /// past its parts the values; after a `=`, the values to send.
    #[serde(default)]
    pub path: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Place {
    Avatar,
    /// A program of this computer.
    Port { port: u16 },
    /// Another device of the local network.
    Device { ip: Ipv4Addr, port: u16 },
}

/// What happens to a message's first value on the way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Change {
    /// `0 to 1 becomes 0 to 255`.
    #[serde(default)]
    pub scale: Option<Scale>,
    /// Never under, never over (after the scale).
    #[serde(default)]
    pub least: Option<f32>,
    #[serde(default)]
    pub most: Option<f32>,
    /// Sent only when it is not what was sent last.
    #[serde(default)]
    pub changed: bool,
    #[serde(default)]
    pub send_as: As,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scale {
    pub from: [f32; 2],
    pub to: [f32; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum As {
    /// The kind it came as.
    #[default]
    Same,
    Decimal,
    Whole,
    OnOff,
}

impl Change {
    pub fn none(&self) -> bool {
        *self == Change::default()
    }

    /// "0 to 1 becomes 0 to 255", and what else it does; none: nothing.
    pub fn says(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(s) = self.scale {
            out.push(tr!("{a} to {b} becomes {c} to {d}", a = number(s.from[0]), b = number(s.from[1]), c = number(s.to[0]), d = number(s.to[1])));
        }
        match (self.least, self.most) {
            (Some(a), Some(b)) => out.push(tr!("kept between {a} and {b}", a = number(a), b = number(b))),
            (Some(a), None) => out.push(tr!("never under {number}", number = number(a))),
            (None, Some(b)) => out.push(tr!("never over {number}", number = number(b))),
            (None, None) => {}
        }
        match self.send_as {
            As::Same => {}
            As::Decimal => out.push(tr("as a decimal number").into()),
            As::Whole => out.push(tr("as a whole number").into()),
            As::OnOff => out.push(tr("as on or off").into()),
        }
        if self.changed {
            out.push(tr("only when it changes").into());
        }
        out
    }
}

/// `0.5`, `255`: at most three decimals, none for nothing.
pub fn number(n: f32) -> String {
    let s = format!("{n:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

impl From {
    pub fn says(&self) -> String {
        match self {
            From::Avatar => tr("My avatar").into(),
            From::Port { port, .. } => tr!("Port {port}", port = port),
        }
    }
}

impl Place {
    pub fn says(&self) -> String {
        match self {
            Place::Avatar => tr("My avatar").into(),
            Place::Port { port } => tr!("Port {port}", port = port),
            Place::Device { ip, port } => format!("{ip}:{port}"), // i18n: not shown in words (an address)
        }
    }

    /// The same place under the name it has here: VRChat's own port is the avatar, this computer's own addresses are this computer.
    fn plain(self, here: &Here) -> Place {
        match self {
            Place::Device { ip, port } if ip.is_loopback() || ip.is_unspecified() || here.mine.contains(&ip) => Place::Port { port }.plain(here),
            Place::Port { port } if port == here.vrchat => Place::Avatar,
            p => p,
        }
    }
}

impl Route {
    pub fn new(from: From, to: Place) -> Route {
        Route { kind: KIND, id: 0, name: String::new(), on: false, muted: false, circled: false, from, only: String::new(), change: Change::default(), to: vec![To { place: to, path: String::new() }] }
    }

    /// The name given to it, or what it does.
    pub fn title(&self) -> String {
        let name = self.name.trim();
        if !name.is_empty() {
            return name.into();
        }
        match self.to.as_slice() {
            [one] => tr!("{from} to {to}", from = self.from.says(), to = lower_avatar(one.place)),
            more => tr!("{from} to {to}", from = self.from.says(), to = tr_n("{count} place", "{count} places", more.len() as u64)),
        }
    }

    /// Which addresses it takes.
    pub fn pattern(&self) -> String {
        let only = self.only.trim();
        match (&self.from, only) {
            (From::Avatar, "") => "/avatar/*".into(), // i18n: not shown (an OSC address)
            (_, "") => "*".into(),
            (_, full) if full.starts_with(['/', '*']) => full.into(),
            (From::Avatar, name) => format!("{PARAMETERS_PREFIX}{name}"),
            (_, name) => format!("/{name}"),
        }
    }

    /// The address it sends to, in the shape [`Glob`] and [`engine::Template`] read; none: as it came.
    fn sends(to: &To) -> Option<String> {
        let path = to.path.trim();
        Some(match (to.place, path) {
            (_, "") => return None,
            (_, full) if full.starts_with('/') => full.into(),
            (Place::Avatar, name) => format!("{PARAMETERS_PREFIX}{name}"),
            (_, name) => format!("/{name}"),
        })
    }

    /// Every address it can send to `to`, as a pattern.
    fn may_send(&self, to: &To) -> String {
        let Some(path) = Route::sends(to) else { return self.pattern() };
        let path = path.split('=').next().unwrap_or_default();
        let mut out = String::new();
        let mut chars = path.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '%' && chars.peek().is_some_and(char::is_ascii_digit) {
                while chars.next_if(char::is_ascii_digit).is_some() {}
                out.push('*');
            } else {
                out.push(c);
            }
        }
        out
    }
}

/// "to my avatar", in the middle of a line.
fn lower_avatar(place: Place) -> String {
    match place {
        Place::Avatar => tr("my avatar").into(),
        Place::Port { port } => tr!("port {port}", port = port),
        p => p.says(),
    }
}

/// What is known of this computer to say whether a route can run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Here {
    /// The port VRChat listens on.
    pub vrchat: u16,
    /// The port N4N0 hears VRChat on, when it listens.
    pub own: Option<u16>,
    /// This computer's addresses on its networks.
    pub mine: Vec<Ipv4Addr>,
}

impl Here {
    pub fn new() -> Here {
        Here { vrchat: VRCHAT_OSC_PORT, ..Here::default() }
    }
}

/// Why a route cannot run, whatever the ports are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum No {
    /// It was made by a newer version.
    Newer,
    /// Its messages would come back to where they start, through itself or with the routes of these names.
    Circle { with: Vec<String> },
    /// It has no port, or none to go to.
    Unfinished,
    /// It would take what is meant for VRChat.
    VrchatsPort { port: u16 },
    /// It would send into N4N0 itself.
    OwnPort { port: u16 },
    /// It would leave the local network.
    Far { ip: Ipv4Addr },
}

impl No {
    pub fn says(&self) -> String {
        match self {
            No::Newer => tr("Made by a newer version of N4N0: kept, and not run").into(),
            No::Circle { with } if with.is_empty() => tr("It would send back to where it starts, in a circle").into(),
            No::Circle { with } => tr!("With {routes}, it would go in a circle", routes = with.join(", ")),
            No::Unfinished => tr("Choose a port").into(),
            No::VrchatsPort { port } => tr!("VRChat listens on port {port} itself: choose another", port = port),
            No::OwnPort { port } => tr!("N4N0 listens on port {port} itself: choose another", port = port),
            No::Far { ip } => tr!("{address} is not on your network", address = ip),
        }
    }
}

/// An address of the local network, where another device of the person's is.
fn near(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local()
}

/// What is wrong with a route on its own.
fn alone(r: &Route, here: &Here) -> Option<No> {
    if r.kind > KIND {
        return Some(No::Newer);
    }
    if let From::Port { port, .. } = r.from {
        if port == 0 {
            return Some(No::Unfinished);
        }
        if port == here.vrchat {
            return Some(No::VrchatsPort { port });
        }
        if here.own == Some(port) {
            return Some(No::OwnPort { port });
        }
    }
    if r.to.is_empty() {
        return Some(No::Unfinished);
    }
    r.to.iter().find_map(|to| match to.place.plain(here) {
        Place::Port { port: 0 } | Place::Device { port: 0, .. } => Some(No::Unfinished),
        Place::Port { port } if here.own == Some(port) => Some(No::OwnPort { port }),
        Place::Device { ip, .. } if !near(ip) => Some(No::Far { ip }),
        _ => None,
    })
}

/// Whether what `a` sends can start `b`.
fn feeds(a: &Route, b: &Route, here: &Here) -> bool {
    let theirs = Glob::new(&b.pattern());
    a.to.iter().any(|to| {
        let there = match (to.place.plain(here), &b.from) {
            // VRChat says what is written to it; a route at the port VRChat sends to hears that too.
            (Place::Avatar, From::Avatar) => true,
            (Place::Avatar, From::Port { port, .. }) => *port == VRCHAT_SENDS_TO,
            (Place::Port { port: p }, From::Port { port, .. }) => p == *port,
            _ => false,
        };
        there && Glob::new(&a.may_send(to)).meets(&theirs)
    })
}

/// Which of the routes that are on can run now, by place in `routes`; and why the others cannot. `first`: those that run already, which
/// keep running when another would close a circle with them.
pub fn check(routes: &[Route], here: &Here, first: &[u64]) -> Vec<Result<(), No>> {
    let mut out: Vec<Result<(), No>> = routes.iter().map(|r| alone(r, here).map_or(Ok(()), Err)).collect();
    let mut order: Vec<usize> = (0..routes.len()).filter(|&i| routes[i].on && out[i].is_ok()).collect();
    order.sort_by_key(|&i| (!first.contains(&routes[i].id), i));
    let mut run: Vec<usize> = Vec::new();
    for i in order {
        match circle(routes, &run, i, here) {
            Some(with) => out[i] = Err(No::Circle { with: with.into_iter().map(|w| routes[w].title()).collect() }),
            None => run.push(i),
        }
    }
    // One that is off is told before it is turned on.
    for i in 0..routes.len() {
        if !routes[i].on && out[i].is_ok() {
            if let Some(with) = circle(routes, &run, i, here) {
                out[i] = Err(No::Circle { with: with.into_iter().map(|w| routes[w].title()).collect() });
            }
        }
    }
    out
}

/// The routes of `run` through which what `new` sends would start it again (none of them: it does so itself).
fn circle(routes: &[Route], run: &[usize], new: usize, here: &Here) -> Option<Vec<usize>> {
    if feeds(&routes[new], &routes[new], here) {
        return Some(Vec::new());
    }
    // The way from `new` to each route reached.
    let mut ways: Vec<Vec<usize>> = run.iter().filter(|&&r| feeds(&routes[new], &routes[r], here)).map(|&r| vec![r]).collect();
    let mut reached: Vec<usize> = ways.iter().map(|w| w[0]).collect();
    let mut at = 0;
    while at < ways.len() {
        let way = ways[at].clone();
        let last = *way.last()?;
        if feeds(&routes[last], &routes[new], here) {
            return Some(way);
        }
        for &r in run {
            if !reached.contains(&r) && feeds(&routes[last], &routes[r], here) {
                reached.push(r);
                ways.push(way.iter().copied().chain([r]).collect());
            }
        }
        at += 1;
    }
    None
}
