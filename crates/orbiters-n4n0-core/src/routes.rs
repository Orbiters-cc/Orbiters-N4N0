//! OSC routes (batch 1237, Enzo: "Include all the features from … OSC Router"): what arrives at one place of this computer, the avatar
//! worn or a port, sent on to others, under another name, scaled, or only when it changes. A route belongs to the computer, not to an
//! account. Here is what a route is, what it makes of a message ([`engine`]), which ones cannot run together ([`check`]) and the
//! reading of an OSCRouter file ([`bring`]); the sockets are the app's (`controller/osc_routes.rs`).
//!
//! A MIDI device ([`midi`]), light channels over the network ([`lights`]) and OSC over a connection ([`wire`]) are places like the others:
//! what they say is made an OSC message at the door, and made theirs again on the way out.
//!
//! No loop. Two routes, or one, that would bring a message back to where it came from never run together: that is seen before
//! anything is sent ([`check`]). A loop closed by another program (it sends back what it is sent) cannot be seen so; the engine finds
//! it by keeping one message back for a moment, and bounds what any loop can send meanwhile ([`engine`]). A route the person keeps on,
//! or one that takes what the avatar says, is only bounded ([`Route::stops_itself`]).

use orbiters_core::osc::{PARAMETERS_PREFIX, VRCHAT_OSC_PORT};
use orbiters_i18n::{tr, tr_n};
use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;

pub mod bring;
pub mod engine;
mod glob;
pub mod lights;
pub mod midi;
#[cfg(test)]
mod tests;
pub mod wire;

pub use glob::Glob;
pub use lights::How;
pub use wire::Wire;

/// The kind of route this program knows; one of a higher number was made by a newer one: kept, shown and not run.
pub const KIND: u32 = 2;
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
    /// The person keeps it on though another program sends its messages straight back.
    #[serde(default)]
    pub stays_on: bool,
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
    /// A MIDI device by its name; a second one of that name is "name (2)".
    Midi { name: String },
    /// The channels of a light universe, each a message `/dmx/<universe>/<channel>`: from this computer, with `others` from its networks.
    Lights {
        how: How,
        universe: u16,
        #[serde(default)]
        others: bool,
    },
    /// OSC over a connection.
    Wire(Wire),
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

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Place {
    Avatar,
    /// A program of this computer.
    Port { port: u16 },
    /// Another device of the local network.
    Device { ip: Ipv4Addr, port: u16 },
    Midi { name: String },
    Lights { how: How, universe: u16, to: Reach },
    Wire(Wire),
}

/// Who hears a light universe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Reach {
    /// The programs of this computer.
    #[default]
    Here,
    Device(Ipv4Addr),
    /// Everybody on the network: Art-Net's broadcast, sACN's group.
    All,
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
            From::Midi { name } => device(name),
            From::Lights { how, universe, .. } => tr!("{protocol} universe {number}", protocol = how.name(), number = universe),
            From::Wire(w) => connection(w),
        }
    }

    /// Where its messages arrive.
    pub fn source(&self, here: &Here) -> engine::Source {
        match self {
            From::Avatar => engine::Source::Avatar,
            From::Port { port, .. } => engine::Source::Port(*port),
            From::Midi { name } => engine::Source::Midi(name.clone()),
            From::Lights { how, universe, .. } => engine::Source::Lights(*how, *universe),
            From::Wire(w) => engine::Source::Wire(w.line(here)),
        }
    }

    /// Whether what `sender` says there counts.
    pub fn hears(&self, sender: Ipv4Addr) -> bool {
        sender.is_loopback()
            || match self {
                From::Port { others, only, .. } => *others && only.is_none_or(|ip| ip == sender),
                From::Lights { others, .. } => *others,
                From::Wire(w) => w.to.is_some() || w.others,
                From::Avatar | From::Midi { .. } => true,
            }
    }
}

fn device(name: &str) -> String {
    if name.is_empty() { tr("A MIDI device").into() } else { name.into() }
}

fn connection(w: &Wire) -> String {
    match w.to {
        Some(ip) if ip.is_loopback() => tr!("Connection to port {port}", port = w.port),
        Some(ip) => tr!("Connection to {address}", address = format!("{ip}:{}", w.port)),
        None => tr!("Connections to port {port} here", port = w.port),
    }
}

impl Place {
    pub fn says(&self) -> String {
        match self {
            Place::Avatar => tr("My avatar").into(),
            Place::Port { port } => tr!("Port {port}", port = port),
            Place::Device { ip, port } => format!("{ip}:{port}"), // i18n: not shown in words (an address)
            Place::Midi { name } => device(name),
            Place::Lights { how, universe, .. } => tr!("{protocol} universe {number}", protocol = how.name(), number = universe),
            Place::Wire(w) => connection(w),
        }
    }

    /// The same place under the name it has here: VRChat's own port is the avatar, this computer's own addresses are this computer.
    pub fn plain(self, here: &Here) -> Place {
        let mine = |ip: Ipv4Addr| ip.is_loopback() || ip.is_unspecified() || here.mine.contains(&ip);
        match self {
            Place::Device { ip, port } if mine(ip) => Place::Port { port }.plain(here),
            Place::Port { port } if port == here.vrchat => Place::Avatar,
            Place::Lights { how, universe, to: Reach::Device(ip) } if mine(ip) => Place::Lights { how, universe, to: Reach::Here },
            // One connection, however it speaks and whoever may call.
            Place::Wire(w) => Place::Wire(Wire { to: w.line(here).to, port: w.port, slip: false, others: false }),
            p => p,
        }
    }
}

impl Route {
    /// The least kind of program that runs it: an older one keeps running those it knows.
    pub fn needs(&self) -> u32 {
        let old = matches!(self.from, From::Avatar | From::Port { .. }) && self.to.iter().all(|t| matches!(t.place, Place::Avatar | Place::Port { .. } | Place::Device { .. }));
        if old { 1 } else { 2 }
    }

    pub fn new(from: From, to: Place) -> Route {
        Route { kind: KIND, id: 0, name: String::new(), on: false, muted: false, circled: false, stays_on: false, from, only: String::new(), change: Change::default(), to: vec![To { place: to, path: String::new() }] }
    }

    /// Whether it turns itself off when it goes in a circle through another program. Never one that takes what the avatar says: a program
    /// writes back to VRChat what it was told without us too, once a frame at most, and nobody minds.
    pub fn stops_itself(&self) -> bool {
        self.from != From::Avatar && !self.stays_on
    }

    /// The name given to it, or what it does.
    pub fn title(&self) -> String {
        let name = self.name.trim();
        if !name.is_empty() {
            return name.into();
        }
        match self.to.as_slice() {
            [one] => tr!("{from} to {to}", from = self.from.says(), to = lower_avatar(&one.place)),
            more => tr!("{from} to {to}", from = self.from.says(), to = tr_n("{count} place", "{count} places", more.len() as u64)),
        }
    }

    /// Which addresses it takes.
    pub fn pattern(&self) -> String {
        let only = self.only.trim();
        match (&self.from, only) {
            (From::Avatar, "") => "/avatar/*".into(), // i18n: not shown (an OSC address)
            (From::Midi { .. }, "") => "/midi/*".into(), // i18n: not shown (an OSC address)
            (From::Lights { universe, .. }, "") => format!("/dmx/{universe}/*"), // i18n: not shown (an OSC address)
            (_, "") => "*".into(),
            (_, full) if full.starts_with(['/', '*']) => full.into(),
            (From::Avatar, name) => format!("{PARAMETERS_PREFIX}{name}"),
            (From::Midi { .. }, name) => format!("/midi/{name}"), // i18n: not shown (an OSC address)
            (From::Lights { universe, .. }, name) => format!("/dmx/{universe}/{name}"), // i18n: not shown (an OSC address)
            (_, name) => format!("/{name}"),
        }
    }

    /// The address it sends to, in the shape [`Glob`] and [`engine::Template`] read; none: as it came.
    fn sends(to: &To) -> Option<String> {
        let path = to.path.trim();
        Some(match (&to.place, path) {
            (_, "") => return None,
            (_, full) if full.starts_with('/') => full.into(),
            (Place::Avatar, name) => format!("{PARAMETERS_PREFIX}{name}"),
            (Place::Midi { .. }, name) => format!("/midi/{name}"), // i18n: not shown (an OSC address)
            (Place::Lights { universe, .. }, name) => format!("/dmx/{universe}/{name}"), // i18n: not shown (an OSC address)
            (_, name) => format!("/{name}"),
        })
    }

    /// Every address it can send to `to`, as a pattern.
    fn may_send(&self, to: &To) -> String {
        // From its channel on, as many as there are values.
        if let Place::Lights { universe, .. } = to.place {
            return format!("/dmx/{universe}/*"); // i18n: not shown (an OSC address)
        }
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
fn lower_avatar(place: &Place) -> String {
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
    /// Its MIDI device is not chosen; which note or knob of it; which light channel.
    NoDevice,
    NoNote,
    NoChannel,
    /// The protocol has no such universe.
    NoUniverse { how: How },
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
            No::NoDevice => tr("Choose a MIDI device").into(),
            No::NoNote => tr("Choose a note or a knob").into(),
            No::NoChannel => tr("Choose a light channel, 1 to 512").into(),
            No::NoUniverse { how } => tr!("{protocol} has universes {first} to {last}", protocol = how.name(), first = how.universes().start(), last = how.universes().end()),
        }
    }
}

/// An address of the local network, where another device of the person's is.
pub(crate) fn near(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local()
}

/// The numbers of what is no route of the person's: ears of their automations, that hear a port or VRChat and send nothing.
pub const EARS: u64 = 1 << 62;

/// The `n`th ear: what comes `from` there, at the addresses of `only`.
pub fn ear(n: usize, from: From, only: &str) -> Route {
    Route { kind: KIND, id: EARS + n as u64, name: String::new(), on: true, muted: true, circled: false, stays_on: false, from, only: only.into(), change: Change::default(), to: Vec::new() }
}

/// Why nothing can be heard at `port` here.
pub fn listens(port: u16, here: &Here) -> Option<No> {
    match port {
        0 => Some(No::Unfinished),
        port if port == here.vrchat => Some(No::VrchatsPort { port }),
        port if here.own == Some(port) => Some(No::OwnPort { port }),
        _ => None,
    }
}

/// What is wrong with a route on its own.
fn alone(r: &Route, here: &Here) -> Option<No> {
    if r.kind > KIND {
        return Some(No::Newer);
    }
    let wire = |w: &Wire| match w.to {
        _ if w.port == 0 => Some(No::Unfinished),
        Some(ip) if w.line(here).to != Some(Ipv4Addr::LOCALHOST) && !near(ip) => Some(No::Far { ip }),
        _ => None,
    };
    let universe = |how: How, n: u16| (!how.universes().contains(&n)).then_some(No::NoUniverse { how });
    let no = match &r.from {
        From::Avatar => None,
        From::Port { port, .. } => listens(*port, here),
        From::Midi { name } => name.is_empty().then_some(No::NoDevice),
        From::Lights { how, universe: n, .. } => universe(*how, *n),
        From::Wire(w) => wire(w),
    };
    if no.is_some() {
        return no;
    }
    if r.to.is_empty() {
        return Some(No::Unfinished);
    }
    r.to.iter().find_map(|to| match to.place.clone().plain(here) {
        Place::Port { port: 0 } | Place::Device { port: 0, .. } => Some(No::Unfinished),
        Place::Port { port } if here.own == Some(port) => Some(No::OwnPort { port }),
        Place::Device { ip, .. } if !near(ip) => Some(No::Far { ip }),
        Place::Midi { name } if name.is_empty() => Some(No::NoDevice),
        Place::Midi { .. } => {
            // What is written out names one; what comes from elsewhere may.
            let path = Route::sends(to).map(|p| p.split('=').next().unwrap_or_default().to_string());
            let none = match &path {
                None => r.from == From::Avatar,
                Some(p) if p.contains(['*', '%']) => false,
                Some(p) => p != midi::RAW && midi::What::of(p).is_none(),
            };
            none.then_some(No::NoNote)
        }
        Place::Lights { to: Reach::Device(ip), .. } if !near(ip) => Some(No::Far { ip }),
        Place::Lights { how, universe: n, .. } => {
            let path = Route::sends(to).map(|p| p.split('=').next().unwrap_or_default().to_string());
            let none = match &path {
                None => r.from == From::Avatar,
                Some(p) if p.contains(['*', '%']) => false,
                Some(p) => lights::channel(p).is_none(),
            };
            universe(how, n).or(none.then_some(No::NoChannel))
        }
        Place::Wire(w) => wire(&w),
        _ => None,
    })
}

/// Whether what `a` sends can start `b`.
fn feeds(a: &Route, b: &Route, here: &Here) -> bool {
    let theirs = Glob::new(&b.pattern());
    a.to.iter().any(|to| {
        let there = match (to.place.clone().plain(here), &b.from) {
            // VRChat says what is written to it; a route at the port VRChat sends to hears that too.
            (Place::Avatar, From::Avatar) => true,
            (Place::Avatar, From::Port { port, .. }) => *port == VRCHAT_SENDS_TO,
            (Place::Port { port: p }, From::Port { port, .. }) => p == *port,
            // (What goes to one device of the network does not come back by itself; what goes to everybody comes here too.)
            (Place::Lights { how: h, universe: u, to: Reach::Here | Reach::All }, From::Lights { how, universe, .. }) => h == *how && u == *universe,
            (Place::Wire(w), From::Wire(other)) => w.meets(*other, here),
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

/// The light channels the routes take, by universe.
pub fn lights_taken(routes: &[Route]) -> Vec<(How, u16, Box<[bool; lights::CHANNELS]>)> {
    let mut out: Vec<(How, u16, Box<[bool; lights::CHANNELS]>)> = Vec::new();
    for r in routes {
        let From::Lights { how, universe, .. } = r.from else { continue };
        let glob = Glob::new(&r.pattern());
        let at = out.iter().position(|(h, u, _)| (*h, *u) == (how, universe)).unwrap_or_else(|| {
            out.push((how, universe, Box::new([false; lights::CHANNELS])));
            out.len() - 1
        });
        for (c, taken) in out[at].2.iter_mut().enumerate() {
            *taken |= glob.takes(&lights::address(universe, c + 1)).is_some();
        }
    }
    out
}
