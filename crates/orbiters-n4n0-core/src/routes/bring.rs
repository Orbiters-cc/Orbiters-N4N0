//! Routes read from a file OSCRouter saved (`.osc.txt`): a line a route, its fields between commas, in quotes where one holds a comma.
//! They arrive switched off. What has no place here is named with why, and nothing in a file is ever run or opens this computer to
//! others: a route that heard another device keeps that device's address and hears this computer until the person says otherwise.

use super::{As, Change, From, Place, Route, Scale, To, KIND, LONGEST_FIELD};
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
    /// The names of those that heard other devices and do not until the person says so.
    pub closed: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Left {
    Script,
    /// What it reads or sends is not OSC.
    NotOsc,
    /// It is sent over a connection (TCP).
    Connection,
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
            Left::NotOsc => tr("it is not plain OSC"),
            Left::Connection => tr("it uses a TCP connection"),
            Left::Group => tr("it uses multicast"),
            Left::NoPort => tr("it has no port"),
            Left::Address => tr("its address is not on your network"),
            Left::Pattern => tr("its pattern cannot be read here"),
            Left::Full => tr("there is no room for more"),
        }
    }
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
pub fn read(text: &str, next: u64, room: usize) -> Option<Brought> {
    let lines: Vec<Vec<String>> = text.trim_start_matches('\u{feff}').lines().map(fields).collect();
    let is_route = |f: &Vec<String>| f.len() >= FIELDS && f[2].trim().parse::<u16>().is_ok() && f[7].trim().parse::<u16>().is_ok();
    let connections: Vec<(&str, u16)> = lines.iter().filter(|f| f.len() == CONNECTION).filter_map(|f| Some((f[3].trim(), f[4].trim().parse().ok()?))).collect();
    let mut out = Brought::default();
    let mut any = false;
    for f in lines.iter().filter(|f| is_route(f)) {
        any = true;
        match route(f, &connections, next + out.routes.len() as u64) {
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

/// A line's route, and whether it heard other devices.
fn route(f: &[String], connections: &[(&str, u16)], id: u64) -> Result<(Route, bool), Left> {
    let at = |n: usize| f.get(n).map_or("", |s| s.trim());
    if !at(11).is_empty() {
        return Err(Left::Script);
    }
    if [13, 14].iter().any(|&n| !matches!(at(n), "" | "0")) {
        return Err(Left::NotOsc);
    }
    let port = |n: usize| at(n).parse::<u16>().ok().filter(|p| *p != 0).ok_or(Left::NoPort);
    let (from, to) = (port(2)?, port(7)?);
    if connections.iter().any(|(ip, p)| (*p == to && *ip == at(6)) || *p == from) {
        return Err(Left::Connection);
    }
    let sender = address(at(1))?;
    let there = match address(at(6))? {
        // Back to whoever sent it.
        None => sender,
        there => there,
    };
    let there = there.filter(|ip| !ip.is_loopback());
    if there.is_some_and(|ip| !super::near(ip)) {
        return Err(Left::Address);
    }
    let (only, path) = (at(3), at(8));
    if (only.contains('*') && only.contains(['?', '['])) || only.len() > super::engine::LONGEST || path.len() > super::engine::LONGEST {
        return Err(Left::Pattern);
    }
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
    let sender = sender.filter(|ip| !ip.is_loopback());
    let place = match there {
        Some(ip) => Place::Device { ip, port: to },
        None if to == VRCHAT_OSC_PORT => Place::Avatar,
        None => Place::Port { port: to },
    };
    let r = Route {
        kind: KIND,
        id,
        name: at(0).chars().take(LONGEST_FIELD).collect(),
        on: false,
        muted: at(16) == "0",
        circled: false,
        from: From::Port { port: from, others: false, only: sender },
        only: only.into(),
        change,
        to: vec![To { place, path: path.into() }],
    };
    Ok((r, sender.is_some()))
}

/// An address of a file: empty, one of this kind, or neither.
fn address(text: &str) -> Result<Option<Ipv4Addr>, Left> {
    if text.contains(',') {
        return Err(Left::Group);
    }
    match text {
        "" | "0.0.0.0" => Ok(None),
        "localhost" => Ok(Some(Ipv4Addr::LOCALHOST)),
        ip => match ip.parse::<Ipv4Addr>() {
            Ok(ip) if ip.is_multicast() || ip.is_broadcast() => Err(Left::Group),
            Ok(ip) => Ok(Some(ip)),
            Err(_) => Err(Left::Address),
        },
    }
}
