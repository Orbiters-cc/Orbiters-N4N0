//! Light channels (DMX) over the network, Art-Net and sACN (E1.31): a universe is 512 channels of 0 to 255, sent whole, many times a second.
//! To a route each channel is a message of its own, `/dmx/<universe>/<channel>`, when it changes ([`Hears`]); what routes write to
//! channels goes out as whole universes, at the pace lights expect ([`Desk`]). The sockets are the app's.

use rosc::{OscMessage, OscType};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddrV4};

pub const CHANNELS: usize = 512;
/// A universe goes out no more often than this (44 times a second is what a DMX line carries), and as often while nothing changes, ms.
pub const FRAME: u64 = 23;
pub const REPEAT: u64 = 800;
/// A sender that said nothing for so long is gone, ms (E1.31, and what Art-Net's nodes hold).
const SACN_LOST: u64 = 2_500;
const ARTNET_LOST: u64 = 10_000;
/// Senders kept of one universe.
const SENDERS: usize = 16;
/// The priority sACN has unless told.
const PRIORITY: u8 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum How {
    ArtNet,
    Sacn,
}

impl How {
    pub const ALL: [How; 2] = [How::ArtNet, How::Sacn];

    pub fn name(self) -> &'static str {
        match self {
            How::ArtNet => "Art-Net", // i18n: not translated (a name)
            How::Sacn => "sACN", // i18n: not translated (a name)
        }
    }

    pub fn port(self) -> u16 {
        match self {
            How::ArtNet => 6_454,
            How::Sacn => 5_568,
        }
    }

    /// The universes it counts.
    pub fn universes(self) -> std::ops::RangeInclusive<u16> {
        match self {
            How::ArtNet => 0..=32_767,
            How::Sacn => 1..=63_999,
        }
    }

    /// Where everybody on the network hears a universe.
    pub fn everybody(self, universe: u16) -> Ipv4Addr {
        match self {
            How::ArtNet => Ipv4Addr::BROADCAST,
            How::Sacn => Ipv4Addr::new(239, 255, (universe >> 8) as u8, universe as u8),
        }
    }
}

/// `/dmx/1/12`.
pub fn address(universe: u16, channel: usize) -> String {
    format!("/dmx/{universe}/{channel}")
}

/// The channel an address names: its last number, whatever is around it (`/dmx/1/12`, `/offset/12`, `/12`).
pub fn channel(address: &str) -> Option<usize> {
    address.rsplit('/').find_map(|p| p.parse::<usize>().ok()).filter(|c| (1..=CHANNELS).contains(c))
}

/// A value as a channel holds it.
pub(super) fn byte(value: &OscType) -> Option<u8> {
    Some(match value {
        OscType::Bool(b) => if *b { 255 } else { 0 },
        OscType::Int(i) => (*i).clamp(0, 255) as u8,
        OscType::Long(l) => (*l).clamp(0, 255) as u8,
        OscType::Float(f) if f.is_finite() => f.round().clamp(0.0, 255.0) as u8,
        OscType::Double(d) if d.is_finite() => d.round().clamp(0.0, 255.0) as u8,
        _ => return None,
    })
}

/// A universe as it arrived.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame<'a> {
    pub universe: u16,
    /// Who among those of one address, and its place in the order.
    pub sender: [u8; 16],
    pub sequence: u8,
    pub priority: u8,
    /// The sender said it stops.
    pub ends: bool,
    pub levels: &'a [u8],
}

const ARTNET_ID: &[u8] = b"Art-Net\0";
const ARTNET_DMX: u16 = 0x5000;
const ACN_ID: &[u8] = b"ASC-E1.17\0\0\0";

/// The universe a datagram carries; none: it carries none (a question of Art-Net's, another protocol, a cut one).
pub fn read(how: How, d: &[u8]) -> Option<Frame<'_>> {
    let two = |at: usize| Some(u16::from_be_bytes([*d.get(at)?, *d.get(at + 1)?]));
    match how {
        How::ArtNet => {
            if d.get(..8)? != ARTNET_ID || u16::from_le_bytes([*d.get(8)?, *d.get(9)?]) != ARTNET_DMX {
                return None;
            }
            let long = usize::from(two(16)?).min(CHANNELS);
            let mut sender = [0; 16];
            sender[0] = *d.get(13)?;
            Some(Frame { universe: u16::from(*d.get(15)? & 0x7f) << 8 | u16::from(*d.get(14)?), sender, sequence: *d.get(12)?, priority: PRIORITY, ends: false, levels: d.get(18..18 + long)? })
        }
        How::Sacn => {
            // Its three layers: E1.17's root, the framing, the levels, whose first is a start code: 0 for channels.
            let is_data = d.get(4..16)? == ACN_ID && d.get(18..22)? == [0, 0, 0, 4] && d.get(40..44)? == [0, 0, 0, 2] && d.get(117)? == &2 && d.get(125)? == &0;
            if !is_data {
                return None;
            }
            let options = *d.get(112)?;
            // Its author's own look at what is not live yet.
            if options & 0x80 != 0 {
                return None;
            }
            let long = usize::from(two(123)?).checked_sub(1)?.min(CHANNELS);
            Some(Frame { universe: two(113)?, sender: d.get(22..38)?.try_into().ok()?, sequence: *d.get(111)?, priority: *d.get(108)?, ends: options & 0x40 != 0, levels: d.get(126..126 + long)? })
        }
    }
}

/// A universe as it is sent. `sender`: who we are, for as long as the program runs.
pub fn write(how: How, universe: u16, sequence: u8, sender: &[u8; 16], ends: bool, levels: &[u8; CHANNELS]) -> Vec<u8> {
    match how {
        How::ArtNet => {
            let mut d = Vec::with_capacity(18 + CHANNELS);
            d.extend_from_slice(ARTNET_ID);
            d.extend_from_slice(&ARTNET_DMX.to_le_bytes());
            // Its version; its order, 0 for none; which input it is of; the universe, low part first; how many channels.
            d.extend_from_slice(&[0, 14, sequence.max(1), 0, universe as u8, (universe >> 8) as u8 & 0x7f, (CHANNELS >> 8) as u8, 0]);
            d.extend_from_slice(levels);
            d
        }
        How::Sacn => {
            let mut d = vec![0u8; 126 + CHANNELS];
            let long = |at: usize| (0x7000 | (638 - at) as u16).to_be_bytes();
            d[1] = 0x10;
            d[4..16].copy_from_slice(ACN_ID);
            d[16..18].copy_from_slice(&long(16));
            d[21] = 4;
            d[22..38].copy_from_slice(sender);
            d[38..40].copy_from_slice(&long(38));
            d[43] = 2;
            d[44..48].copy_from_slice(b"N4N0");
            d[108] = PRIORITY;
            d[111] = sequence;
            d[112] = if ends { 0x40 } else { 0 };
            d[113..115].copy_from_slice(&universe.to_be_bytes());
            d[115..117].copy_from_slice(&long(115));
            d[117..119].copy_from_slice(&[2, 0xa1]);
            d[122] = 1;
            d[123..125].copy_from_slice(&(CHANNELS as u16 + 1).to_be_bytes());
            d[126..].copy_from_slice(levels);
            d
        }
    }
}

/// One of the senders of a universe.
struct Sender {
    who: (Ipv4Addr, [u8; 16]),
    at: u64,
    sequence: u8,
    priority: u8,
    levels: [u8; CHANNELS],
}

struct Universe {
    /// The channels some route takes.
    wanted: Box<[bool; CHANNELS]>,
    senders: Vec<Sender>,
    /// As routes know it; none: they were told nothing yet.
    told: Option<Box<[u8; CHANNELS]>>,
}

/// The universes routes take: of what arrives, the channels that changed. Several senders of one universe are put together as lights do:
/// the highest priority, and of equals the highest level of each channel.
#[derive(Default)]
pub struct Hears {
    all: HashMap<(How, u16), Universe>,
}

impl Hears {
    /// Which channels of which universes are taken from now on.
    pub fn wants(&mut self, wanted: impl IntoIterator<Item = (How, u16, Box<[bool; CHANNELS]>)>) {
        let mut before = std::mem::take(&mut self.all);
        for (how, universe, wanted) in wanted {
            let was = before.remove(&(how, universe)).filter(|u| u.wanted == wanted);
            self.all.insert((how, universe), was.unwrap_or(Universe { wanted, senders: Vec::new(), told: None }));
        }
    }

    pub fn take(&mut self, how: How, from: Ipv4Addr, datagram: &[u8], now: u64) -> Option<(u16, Vec<OscMessage>)> {
        let f = read(how, datagram)?;
        let u = self.all.get_mut(&(how, f.universe))?;
        let lost = if how == How::Sacn { SACN_LOST } else { ARTNET_LOST };
        let who = (from, f.sender);
        u.senders.retain(|s| now.saturating_sub(s.at) < lost && !(f.ends && s.who == who));
        if !f.ends {
            let full = u.senders.len() >= SENDERS;
            let s = match u.senders.iter().position(|s| s.who == who) {
                Some(at) => {
                    let s = &mut u.senders[at];
                    // One that was overtaken on the way (Art-Net's 0: its sender keeps no order).
                    let step = f.sequence.wrapping_sub(s.sequence) as i8;
                    if !(how == How::ArtNet && f.sequence == 0) && step <= 0 && step > -20 {
                        return None;
                    }
                    s
                }
                None if full => return None,
                None => {
                    u.senders.push(Sender { who, at: now, sequence: 0, priority: 0, levels: [0; CHANNELS] });
                    u.senders.last_mut()?
                }
            };
            (s.at, s.sequence, s.priority) = (now, f.sequence, f.priority);
            s.levels[..f.levels.len()].copy_from_slice(f.levels);
        }
        // With nobody left the lights stay as they are.
        let first = u.senders.iter().map(|s| s.priority).max()?;
        let mut levels = [0u8; CHANNELS];
        for s in u.senders.iter().filter(|s| s.priority == first) {
            for (l, new) in levels.iter_mut().zip(&s.levels) {
                *l = (*l).max(*new);
            }
        }
        let told = u.told.as_deref();
        let out = (0..CHANNELS).filter(|&c| u.wanted[c] && told.is_none_or(|t| t[c] != levels[c])).map(|c| OscMessage { addr: address(f.universe, c + 1), args: vec![OscType::Int(i32::from(levels[c]))] }).collect();
        u.told = Some(Box::new(levels));
        Some((f.universe, out))
    }
}

/// Where a universe goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Goal {
    pub how: How,
    pub universe: u16,
    pub to: SocketAddrV4,
}

struct Sheet {
    levels: Box<[u8; CHANNELS]>,
    sequence: u8,
    changed: bool,
    /// When it went last.
    at: Option<u64>,
}

/// What routes wrote to the channels of others.
pub struct Desk {
    me: [u8; 16],
    all: HashMap<Goal, Sheet>,
}

impl Desk {
    pub fn new(me: [u8; 16]) -> Desk {
        Desk { me, all: HashMap::new() }
    }

    /// Writes a message's values from its channel on.
    pub fn write(&mut self, goal: Goal, message: &OscMessage) {
        let Some(first) = channel(&message.addr) else { return };
        let s = self.all.entry(goal).or_insert_with(|| Sheet { levels: Box::new([0; CHANNELS]), sequence: 0, changed: true, at: None });
        for (level, new) in s.levels[first - 1..].iter_mut().zip(&message.args) {
            if let Some(new) = byte(new) {
                s.changed |= *level != new;
                *level = new;
            }
        }
    }

    /// The universes to send now, and when to ask again (ms from now); none: there is none.
    pub fn due(&mut self, now: u64, out: &mut Vec<(Goal, Vec<u8>)>) -> Option<u64> {
        let mut next: Option<u64> = None;
        for (goal, s) in &mut self.all {
            let since = s.at.map(|at| now.saturating_sub(at));
            let wait = if s.changed { FRAME } else { REPEAT };
            let left = since.map_or(0, |since| wait.saturating_sub(since));
            let left = if left == 0 {
                s.sequence = s.sequence.wrapping_add(1);
                out.push((*goal, write(goal.how, goal.universe, s.sequence, &self.me, false, &s.levels)));
                (s.changed, s.at) = (false, Some(now));
                REPEAT
            } else {
                left
            };
            next = Some(next.map_or(left, |n| n.min(left)));
        }
        next
    }

    /// Only these from now on; the last word to the others is added to `out` (sACN says that it ends; Art-Net falls silent).
    pub fn keep(&mut self, goals: &[Goal], out: &mut Vec<(Goal, Vec<u8>)>) {
        let me = self.me;
        self.all.retain(|goal, s| {
            let stays = goals.contains(goal);
            if !stays && goal.how == How::Sacn && s.at.is_some() {
                for n in 1..=3 {
                    out.push((*goal, write(goal.how, goal.universe, s.sequence.wrapping_add(n), &me, true, &s.levels)));
                }
            }
            stays
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: [u8; 16] = [7; 16];
    const IP: Ipv4Addr = Ipv4Addr::LOCALHOST;

    fn levels(some: &[(usize, u8)]) -> [u8; CHANNELS] {
        let mut all = [0; CHANNELS];
        for (c, v) in some {
            all[c - 1] = *v;
        }
        all
    }

    fn all() -> Box<[bool; CHANNELS]> {
        Box::new([true; CHANNELS])
    }

    fn said(out: Option<(u16, Vec<OscMessage>)>) -> Vec<(String, i32)> {
        out.map(|o| o.1).unwrap_or_default().into_iter().map(|m| (m.addr, match m.args[0] { OscType::Int(i) => i, _ => -1 })).collect()
    }

    #[test]
    fn a_universe_is_read_as_it_was_written_and_laid_out_as_the_standards_say() {
        for how in How::ALL {
            let (first, last) = (*how.universes().start(), *how.universes().end());
            for universe in [first, 1, 300, last] {
                let d = write(how, universe, 9, &ME, false, &levels(&[(1, 5), (512, 255)]));
                let f = read(how, &d).unwrap();
                assert_eq!((f.universe, f.sequence, f.ends, f.levels.len()), (universe, 9, false, 512), "{how:?}");
                assert_eq!((f.levels[0], f.levels[511], f.levels[1]), (5, 255, 0));
                for cut in 0..d.len() {
                    // A datagram of any length is read or refused.
                    let _ = read(how, &d[..cut]);
                }
            }
        }
        // Art-Net 4, ArtDmx: the identifier, 0x5000 low byte first, version 14, universe 0x0102 as sub-uni 2 and net 1, 512 high byte first.
        let a = write(How::ArtNet, 0x0102, 1, &ME, false, &levels(&[]));
        assert_eq!(&a[..18], b"Art-Net\0\x00\x50\x00\x0e\x01\x00\x02\x01\x02\x00");
        assert_eq!(a.len(), 530);
        // E1.31: 638 bytes, the lengths of its layers counted from each to the end, start code 0.
        let s = write(How::Sacn, 0x0102, 1, &ME, true, &levels(&[]));
        assert_eq!(s.len(), 638);
        assert_eq!((&s[0..4], &s[16..18], &s[38..40], &s[115..117]), (&[0, 0x10, 0, 0][..], &[0x72, 0x6e][..], &[0x72, 0x58][..], &[0x72, 0x0b][..]));
        assert_eq!((s[108], s[112], &s[113..115], &s[117..126]), (100, 0x40, &[1, 2][..], &[2, 0xa1, 0, 0, 0, 1, 2, 1, 0][..]));
        assert!(read(How::Sacn, &s).unwrap().ends);
        assert_eq!(How::Sacn.everybody(0x0102), Ipv4Addr::new(239, 255, 1, 2));
        assert_eq!(read(How::ArtNet, b"Art-Net\0\x00\x20\x00\x0e\x00\x00"), None, "a question who is there");
    }

    #[test]
    fn only_what_changed_of_what_is_taken_is_said() {
        let mut h = Hears::default();
        let mut some = Box::new([false; CHANNELS]);
        (some[0], some[4]) = (true, true);
        h.wants([(How::Sacn, 1, some.clone())]);
        let mut n = 0;
        let mut goes = |h: &mut Hears, l: &[(usize, u8)], now| {
            n += 1;
            said(h.take(How::Sacn, IP, &write(How::Sacn, 1, n, &ME, false, &levels(l)), now))
        };
        assert_eq!(goes(&mut h, &[(1, 3), (2, 9)], 0), [("/dmx/1/1".to_string(), 3), ("/dmx/1/5".to_string(), 0)], "as it is, once");
        assert_eq!(goes(&mut h, &[(1, 3), (2, 10)], 20), [], "another channel");
        assert_eq!(goes(&mut h, &[(5, 200)], 40), [("/dmx/1/1".to_string(), 0), ("/dmx/1/5".to_string(), 200)]);
        h.wants([(How::Sacn, 1, some)]);
        assert_eq!(goes(&mut h, &[(5, 200)], 60), [], "the same routes: nothing is said again");
        assert!(h.take(How::Sacn, IP, &write(How::Sacn, 2, 1, &ME, false, &levels(&[])), 80).is_none(), "a universe nobody takes");
        assert!(h.take(How::ArtNet, IP, &write(How::ArtNet, 1, 1, &ME, false, &levels(&[])), 80).is_none());
    }

    #[test]
    fn one_overtaken_is_left_and_several_senders_are_put_together() {
        let mut h = Hears::default();
        h.wants([(How::Sacn, 1, all())]);
        let d = |who: u8, n: u8, priority: u8, ends: bool, l: &[(usize, u8)]| {
            let mut d = write(How::Sacn, 1, n, &[who; 16], ends, &levels(l));
            d[108] = priority;
            d
        };
        let mut take = |d: Vec<u8>, now| said(h.take(How::Sacn, IP, &d, now));
        assert_eq!(take(d(1, 10, 100, false, &[(1, 50)]), 0).len(), 512);
        assert_eq!(take(d(1, 9, 100, false, &[(1, 60)]), 1), [], "older");
        assert_eq!(take(d(2, 1, 100, false, &[(1, 40), (2, 8)]), 2), [("/dmx/1/2".to_string(), 8)], "the higher of each");
        assert_eq!(take(d(3, 1, 150, false, &[(1, 1)]), 3), [("/dmx/1/1".to_string(), 1), ("/dmx/1/2".to_string(), 0)], "the first in rank alone");
        assert_eq!(take(d(3, 2, 150, true, &[]), 4), [("/dmx/1/1".to_string(), 50), ("/dmx/1/2".to_string(), 8)], "it ended");
        assert_eq!(take(d(2, 2, 100, false, &[(1, 40), (2, 8)]), 3_000), [("/dmx/1/1".to_string(), 40)], "the other said nothing for long");
        assert_eq!(take(d(2, 3, 100, true, &[]), 3_010), [], "with nobody left it stays as it is");
        assert_eq!(take(d(2, 200, 100, false, &[(1, 41), (2, 8)]), 3_020), [("/dmx/1/1".to_string(), 41)], "and begins anew at any place");
    }

    #[test]
    fn what_is_written_goes_out_whole_at_the_pace_of_lights() {
        let mut desk = Desk::new(ME);
        let goal = Goal { how: How::Sacn, universe: 1, to: SocketAddrV4::new(IP, 5_568) };
        let says = |addr: &str, all: &[OscType]| OscMessage { addr: addr.into(), args: all.to_vec() };
        let mut out = Vec::new();
        assert_eq!(desk.due(0, &mut out), None, "nothing written, nothing sent");
        desk.write(goal, &says("/dmx/1/10", &[OscType::Int(300), OscType::Bool(true), OscType::Float(12.6), OscType::String("x".into())]));
        desk.write(goal, &says("/level", &[OscType::Int(1)]));
        desk.write(goal, &says("/512", &[OscType::Int(9), OscType::Int(9)]));
        assert_eq!(desk.due(0, &mut out), Some(REPEAT));
        let f = read(How::Sacn, &out[0].1).unwrap();
        assert_eq!((&f.levels[8..14], f.levels[511]), (&[0, 255, 255, 13, 0, 0][..], 9));
        out.clear();
        for now in 1..=1_000 {
            desk.write(goal, &says("/offset/10", &[OscType::Int(now as i32 % 200)]));
            desk.due(now, &mut out);
        }
        assert!((40..=44).contains(&out.len()), "{} a second", out.len());
        out.clear();
        let mut now = 1_000;
        for _ in 0..4 {
            now += desk.due(now, &mut out).unwrap();
        }
        assert!(now >= 1_000 + 2 * REPEAT && out.len() <= 4, "nothing new: now and then");
        out.clear();
        desk.keep(&[goal], &mut out);
        assert!(out.is_empty());
        desk.keep(&[], &mut out);
        assert!(out.len() == 3 && out.iter().all(|(_, d)| read(How::Sacn, d).unwrap().ends), "it says that it ends");
        assert_eq!(desk.due(9_000, &mut out), None);
    }
}
