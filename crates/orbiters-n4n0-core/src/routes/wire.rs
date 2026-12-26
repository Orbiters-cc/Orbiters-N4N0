//! OSC over a connection (TCP): where one message ends and the next begins, in the two ways there are, OSC 1.0's (its length first) and
//! 1.1's (SLIP: a byte of its own between them). What arrives is read either way, by how it begins. The sockets are the app's.

use super::Here;
use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;

/// A connection: whom it calls, or the port it waits on for calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Wire {
    /// None: others call, at [`Wire::port`].
    #[serde(default)]
    pub to: Option<Ipv4Addr>,
    pub port: u16,
    /// What is sent has OSC 1.1's marks, not 1.0's lengths.
    #[serde(default)]
    pub slip: bool,
    /// Calls of other devices are taken too.
    #[serde(default)]
    pub others: bool,
}

impl Wire {
    /// The connection itself, however it speaks: two routes that name one share it, each in its direction.
    pub fn line(self, here: &Here) -> Line {
        Line { to: self.to.map(|ip| if ip.is_loopback() || ip.is_unspecified() || here.mine.contains(&ip) { Ipv4Addr::LOCALHOST } else { ip }), port: self.port }
    }

    /// Whether what is sent over this one arrives at `other`: the two ends of one connection, both here.
    pub(super) fn meets(self, other: Wire, here: &Here) -> bool {
        let (a, b) = (self.line(here), other.line(here));
        a.port == b.port && matches!((a.to, b.to), (Some(Ipv4Addr::LOCALHOST), None) | (None, Some(Ipv4Addr::LOCALHOST)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Line {
    pub to: Option<Ipv4Addr>,
    pub port: u16,
}

/// The largest message taken: more is no OSC of ours to read, and the connection is let go.
pub const LARGEST: usize = 1 << 16;

const END: u8 = 0xc0;
const ESC: u8 = 0xdb;
const ESC_END: u8 = 0xdc;
const ESC_ESC: u8 = 0xdd;

/// `packet` as it travels.
pub fn packed(packet: &[u8], slip: bool) -> Vec<u8> {
    if !slip {
        return [&(packet.len() as u32).to_be_bytes()[..], packet].concat();
    }
    let mut out = Vec::with_capacity(packet.len() + 2);
    out.push(END);
    for b in packet {
        match *b {
            END => out.extend([ESC, ESC_END]),
            ESC => out.extend([ESC, ESC_ESC]),
            b => out.push(b),
        }
    }
    out.push(END);
    out
}

/// Cuts what arrives into its messages.
#[derive(Default)]
pub struct Cutter {
    held: Vec<u8>,
    slip: Option<bool>,
}

/// What came is no OSC over a connection.
#[derive(Debug, PartialEq, Eq)]
pub struct NotOsc;

impl Cutter {
    /// Which way the other side speaks; none: it said nothing yet.
    pub fn slip(&self) -> Option<bool> {
        self.slip
    }

    /// Adds `bytes`; hands over each whole packet.
    pub fn take(&mut self, bytes: &[u8], mut each: impl FnMut(&[u8])) -> Result<(), NotOsc> {
        self.held.extend_from_slice(bytes);
        // A length under 16 MB begins with 0; SLIP with its mark, or at once with an address.
        let Some(first) = self.held.first() else { return Ok(()) };
        let slip = *self.slip.get_or_insert(*first != 0);
        let mut at = 0;
        loop {
            let left = &self.held[at..];
            if slip {
                let Some(end) = left.iter().position(|b| *b == END) else {
                    if left.len() > LARGEST * 2 {
                        return Err(NotOsc);
                    }
                    break;
                };
                if end > 0 {
                    each(&unescaped(&left[..end])?);
                }
                at += end + 1;
            } else {
                let Some(long) = left.first_chunk::<4>().map(|l| u32::from_be_bytes(*l) as usize) else { break };
                if long > LARGEST {
                    return Err(NotOsc);
                }
                let Some(packet) = left.get(4..4 + long) else { break };
                if long > 0 {
                    each(packet);
                }
                at += 4 + long;
            }
        }
        self.held.drain(..at);
        Ok(())
    }
}

fn unescaped(bytes: &[u8]) -> Result<Vec<u8>, NotOsc> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut all = bytes.iter();
    while let Some(b) = all.next() {
        out.push(match (*b == ESC).then(|| all.next()) {
            None => *b,
            Some(Some(&ESC_END)) => END,
            Some(Some(&ESC_ESC)) => ESC,
            Some(_) => return Err(NotOsc),
        });
    }
    if out.len() > LARGEST { Err(NotOsc) } else { Ok(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_cut_out_however_they_arrive() {
        let all: [&[u8]; 4] = [b"/a\0\0", &[1, END, 2, ESC, 3], &[7; 300], &[END]];
        for slip in [false, true] {
            let sent: Vec<u8> = all.iter().flat_map(|p| packed(p, slip)).collect();
            for step in [1, 3, 7, sent.len()] {
                let (mut c, mut got) = (Cutter::default(), Vec::new());
                for part in sent.chunks(step) {
                    c.take(part, |p| got.push(p.to_vec())).unwrap();
                }
                assert_eq!(got, all, "slip {slip}, {step} at a time");
                assert_eq!(c.slip(), Some(slip));
                assert!(c.held.is_empty());
            }
        }
        // SLIP with a mark at the end only.
        let (mut c, mut got) = (Cutter::default(), Vec::new());
        c.take(b"/a\0\0\xc0/b\0\0\xc0", |p| got.push(p.to_vec())).unwrap();
        assert_eq!(got, [b"/a\0\0".to_vec(), b"/b\0\0".to_vec()]);
    }

    #[test]
    fn what_is_no_osc_is_let_go_before_it_fills_anything() {
        assert_eq!(Cutter::default().take(&[0, 0xff, 0xff, 0xff, 1], |_| {}), Err(NotOsc), "a length of 16 MB");
        let mut c = Cutter::default();
        let went = (0..100).find(|_| c.take(&[b'x'; 4_096], |_| {}).is_err());
        assert!(went.is_some_and(|n| n <= 33), "no end to it");
        assert_eq!(Cutter::default().take(&[END, ESC, 1, END], |_| {}), Err(NotOsc));
    }

    #[test]
    fn the_two_ends_of_one_connection_meet() {
        let here = Here { mine: vec![Ipv4Addr::new(192, 168, 1, 5)], ..Here::new() };
        let w = |to: Option<[u8; 4]>, port| Wire { to: to.map(Ipv4Addr::from), port, slip: false, others: false };
        let waits = w(None, 9_100);
        assert!(w(Some([127, 0, 0, 1]), 9_100).meets(waits, &here) && waits.meets(w(Some([192, 168, 1, 5]), 9_100), &here));
        assert!(!w(Some([192, 168, 1, 9]), 9_100).meets(waits, &here) && !waits.meets(waits, &here) && !w(None, 9_101).meets(w(Some([127, 0, 0, 1]), 9_100), &here));
        assert_eq!(Wire { slip: true, others: true, ..waits }.line(&here), waits.line(&here), "however it speaks");
    }
}
