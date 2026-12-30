//! Routes read from a file OSCRouter saved (`.osc.txt`): a line a route, its fields between commas, in quotes where one holds a comma.
//! They arrive switched off. What has no place here is named with why, and nothing in a file is ever run or opens this computer to
//! others: a route that heard another device keeps that device's address and hears this computer until the person says otherwise.

use super::{lights, midi, As, Change, From, How, Place, Reach, Route, Scale, To, Wire, LONGEST_FIELD};
use orbiters_core::osc::VRCHAT_OSC_PORT;
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;

/// The fields a route's line has at least, and a connection's.
const FIELDS: usize = 11;
const CONNECTION: usize = 5;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Brought {
    pub routes: Vec<Route>,
    /// Those that stay behind: their name there and why.
    pub left: Vec<(String, Left)>,
    /// The names of those that heard or spoke to the network at large and do not until the person says so.
    pub closed: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Left {
    Script,
    /// What it reads or sends is a protocol there is no place for here (stage tracking, show control).
    NotOsc,
    /// It joins several light channels in one message, or sets something of the lights but their channels.
    Lights,
    /// Its MIDI device is known there by a number, and there is none of that number here.
    Device,
    /// It is sent to a group of devices (multicast).
    Group,
    NoPort,
    /// Its address cannot be read, or is not of the local network.
    Address,
    /// Its pattern has more than `*`.
    Pattern,
    /// There are as many as can be kept.
    Full,
}

impl Left {
    pub fn says(self) -> &'static str {
        match self {
            Left::Script => tr("it runs a script"),
            Left::NotOsc => tr("it uses stage tracking or show control"),
            Left::Lights => tr("it joins several light channels in one message"),
            Left::Device => tr("its MIDI device is not connected"),
            Left::Group => tr("it uses multicast"),
            Left::NoPort => tr("it has no port"),
            Left::Address => tr("its address is not on your network"),
            Left::Pattern => tr("its pattern cannot be read here"),
            Left::Full => tr("there is no room for more"),
        }
    }
}

/// The names of the MIDI devices connected, in the system's own order: a file says only their place in it.
#[derive(Clone, Debug, Default)]
pub struct Devices {
    pub ins: Vec<String>,
    pub outs: Vec<String>,
}

/// A connection of a file.
struct Connection {
    wire: Wire,
    /// It took calls of the network, or called one of it.
    at: String,
}

/// The fields of a line: `"a,b"` is one, `""` in quotes a quote.
fn fields(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quoted = false;
    let mut chars = line.trim_end_matches(['\r', '\n']).chars().peekable();
    while let Some(c) = chars.next() {
        let last = out.len() - 1;
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                out[last].push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(String::new()),
            c => out[last].push(c),
        }
    }
    out
}

/// The routes of a file, numbered from `next` on, `room` of them at most; none: it is not one of OSCRouter's.
pub fn read(text: &str, next: u64, room: usize, devices: &Devices) -> Option<Brought> {
    let lines: Vec<Vec<String>> = text.trim_start_matches('\u{feff}').lines().map(fields).collect();
    let is_route = |f: &Vec<String>| f.len() >= FIELDS && f[2].trim().parse::<u16>().is_ok() && f[7].trim().parse::<u16>().is_ok();
    // Its name, whether it waits for calls, how its messages are cut, its address and port.
    let connections: Vec<Connection> = lines
        .iter()
        .filter(|f| f.len() == CONNECTION)
        .filter_map(|f| {
            let ip = f[3].trim();
            let waits = !matches!(f[1].trim(), "" | "0");
            let to = if waits { None } else { Some(address(ip).ok()?.unwrap_or(Ipv4Addr::LOCALHOST)) };
            Some(Connection { wire: Wire { to, port: f[4].trim().parse().ok().filter(|p| *p != 0)?, slip: f[2].trim() == "1", others: false }, at: ip.into() })
        })
        .collect();
    let mut out = Brought::default();
    let mut any = false;
    for f in lines.iter().filter(|f| is_route(f)) {
        any = true;
        match route(f, &connections, devices, next + out.routes.len() as u64) {
            Ok(_) if out.routes.len() >= room => out.left.push((name(f), Left::Full)),
            Ok((r, closed)) => {
                if closed {
                    out.closed.push(r.title());
                }
                out.routes.push(r);
            }
            Err(why) => out.left.push((name(f), why)),
        }
    }
    any.then_some(out)
}

/// Its name there, or its two ports.
fn name(f: &[String]) -> String {
    let name: String = f[0].trim().chars().take(LONGEST_FIELD).collect();
    if name.is_empty() { format!("{} → {}", f[2].trim(), f[7].trim()) } else { name } // i18n: not shown in words (two ports)
}

/// What a line's side speaks.
#[derive(Clone, Copy, PartialEq)]
enum Speaks {
    Osc,
    Lights(How),
    Midi,
}

fn speaks(field: &str) -> Result<Speaks, Left> {
    match field {
        "" | "0" => Ok(Speaks::Osc),
        "2" => Ok(Speaks::Lights(How::Sacn)),
        "3" => Ok(Speaks::Lights(How::ArtNet)),
        "4" => Ok(Speaks::Midi),
        _ => Err(Left::NotOsc),
    }
}

/// A line's route, and whether it heard or spoke to the network at large.
fn route(f: &[String], connections: &[Connection], devices: &Devices, id: u64) -> Result<(Route, bool), Left> {
    let at = |n: usize| f.get(n).map_or("", |s| s.trim());
    if !at(11).is_empty() {
        return Err(Left::Script);
    }
    let (comes, goes) = (speaks(at(13))?, speaks(at(14))?);
    let number = |n: usize| at(n).parse::<u16>().map_err(|_| Left::NoPort);
    let port = |n: usize| number(n).and_then(|p| if p == 0 { Err(Left::NoPort) } else { Ok(p) });
    let universe = |n: usize, how: How| number(n).and_then(|u| if how.universes().contains(&u) { Ok(u) } else { Err(Left::NoPort) });
    let device = |n: usize, all: &[String]| number(n).and_then(|p| all.get(usize::from(p)).cloned().ok_or(Left::Device));
    let (mut only, mut path) = (at(3).to_string(), at(8).to_string());
    if (only.contains('*') && only.contains(['?', '['])) || only.len() > super::engine::LONGEST || path.len() > super::engine::LONGEST {
        return Err(Left::Pattern);
    }
    let sender = address(at(1));
    let mut closed = false;
    let from = match comes {
        Speaks::Osc => {
            let from = port(2)?;
            let ip = sender?.filter(|ip| !ip.is_loopback());
            match connections.iter().find(|c| c.wire.port == from) {
                Some(c) => {
                    closed = c.wire.to.is_none() && !matches!(c.at.as_str(), "127.0.0.1" | "localhost");
                    From::Wire(c.wire)
                }
                None => {
                    closed = ip.is_some();
                    From::Port { port: from, others: false, only: ip }
                }
            }
        }
        // (Its address there is the one of this computer it listens at.)
        Speaks::Lights(how) => {
            closed = true;
            From::Lights { how, universe: universe(2, how)?, others: false }
        }
        // It names the message's bytes, whatever was written.
        Speaks::Midi => {
            only = midi::RAW.into();
            From::Midi { name: device(2, &devices.ins)? }
        }
    };
    if let From::Lights { .. } = from {
        // `%5` there is channel 5; here a channel is a message of its own, and its level the value.
        match channels(&path).as_slice() {
            [] if path.is_empty() && matches!(goes, Speaks::Lights(_)) => only.clear(),
            [one] => {
                path = path.replace(&format!("%{one}"), "%4");
                only = one.to_string();
            }
            _ => return Err(Left::Lights),
        }
    }
    let place = match goes {
        Speaks::Osc => {
            let to = port(7)?;
            let there = match address(at(6))? {
                // Back to whoever sent it.
                None => address(at(1)).ok().flatten(),
                there => there,
            };
            let there = there.filter(|ip| !ip.is_loopback());
            if there.is_some_and(|ip| !super::near(ip)) {
                return Err(Left::Address);
            }
            let same = |c: &&Connection| c.wire.port == to && (c.wire.to.is_none() || c.wire.to == Some(there.unwrap_or(Ipv4Addr::LOCALHOST)));
            match (connections.iter().find(same), there) {
                (Some(c), _) => Place::Wire(c.wire),
                (None, Some(ip)) => Place::Device { ip, port: to },
                (None, None) if to == VRCHAT_OSC_PORT => Place::Avatar,
                (None, None) => Place::Port { port: to },
            }
        }
        Speaks::Lights(how) => {
            if path.to_ascii_lowercase().contains("priority") {
                return Err(Left::Lights);
            }
            // Its messages all begin at the first channel unless they say another.
            if path.is_empty() && !matches!(from, From::Lights { .. }) && !only.contains("offset") {
                path = "1".into();
            }
            closed = true;
            Place::Lights { how, universe: if at(7).is_empty() { universe(2, how)? } else { universe(7, how)? }, to: Reach::Here }
        }
        Speaks::Midi => {
            if path.starts_with("/msc") {
                return Err(Left::NotOsc);
            }
            // Whatever its name there, the values are the bytes.
            path = match path.split_once('=') {
                Some((_, values)) => format!("{}={values}", midi::RAW), // i18n: not shown (an OSC address)
                None => midi::RAW.into(),
            };
            Place::Midi { name: device(7, &devices.outs)? }
        }
    };
    let n = |i: usize| at(i).parse::<f32>().ok().filter(|v| v.is_finite());
    let [a, b, c, d] = [n(4), n(5), n(9), n(10)];
    let mut change = Change::default();
    if let (Some(a), Some(b), Some(c), Some(d)) = (a, b, c, d) {
        change.scale = Some(Scale { from: [a, b], to: [c, d] });
    } else {
        change.least = a.into_iter().chain(c).reduce(f32::max);
        change.most = b.into_iter().chain(d).reduce(f32::min);
    }
    if !change.none() {
        change.send_as = As::Decimal;
    }
    let mut r = Route {
        kind: 0,
        id,
        name: at(0).chars().take(LONGEST_FIELD).collect(),
        on: false,
        muted: at(16) == "0",
        circled: false,
        stays_on: false,
        from,
        only,
        change,
        to: vec![To { place, path }],
    };
    r.kind = r.needs();
    Ok((r, closed))
}

/// The light channels a path names (`%5`), each once.
fn channels(path: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for part in path.split('%').skip(1) {
        let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
        match digits.parse::<usize>() {
            Ok(n) if (1..=lights::CHANNELS).contains(&n) => {
                if !out.contains(&n) {
                    out.push(n);
                }
            }
            _ => {}
        }
    }
    out
}

/// An address of a file: empty, one of this kind, or neither.
fn address(text: &str) -> Result<Option<Ipv4Addr>, Left> {
    if text.contains(',') {
        return Err(Left::Group);
    }
    match text {
        "" | "0.0.0.0" => Ok(None), // network: not a socket (what a file says)
        "localhost" => Ok(Some(Ipv4Addr::LOCALHOST)),
        ip => match ip.parse::<Ipv4Addr>() {
            Ok(ip) if ip.is_multicast() || ip.is_broadcast() => Err(Left::Group),
            Ok(ip) => Ok(Some(ip)),
            Err(_) => Err(Left::Address),
        },
    }
}
