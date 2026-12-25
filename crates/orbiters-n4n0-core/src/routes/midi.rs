//! A MIDI message as an OSC one and back: `/midi/1/note/60`, `/midi/1/control/7`, `/midi/1/program`, `/midi/1/pitch`, channels 1 to 16 and
//! the value first. A note let go is its note at 0. `/midi` alone carries the message's own bytes, as OSCRouter writes them, for whoever
//! asks for exactly that. The devices are the app's (`controller/midi.rs`).

use orbiters_i18n::tr;
use rosc::{OscMessage, OscType};
use serde::{Deserialize, Serialize};

/// Every message by its bytes, as OSCRouter names it.
pub const RAW: &str = "/midi";
/// The most a value is, and a pitch wheel's.
pub const VALUE_MOST: u16 = 127;
pub const PITCH_MOST: u16 = 16_383;

/// Which pad, key, knob or wheel of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum What {
    Note(u8),
    Control(u8),
    Pitch,
    Program,
}

/// One of them moved: its channel (1 to 16) and to what.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Moved {
    pub channel: u8,
    pub what: What,
    pub value: u16,
}

impl What {
    pub fn most(self) -> u16 {
        if self == What::Pitch { PITCH_MOST } else { VALUE_MOST }
    }

    /// "Note 60", as the devices' own papers count them.
    pub fn says(self) -> String {
        match self {
            What::Note(n) => tr!("Note {number}", number = n),
            What::Control(n) => tr!("Knob {number}", number = n),
            What::Pitch => tr("Pitch wheel").into(),
            What::Program => tr("Program").into(),
        }
    }

    /// `/midi/1/note/60`.
    pub fn address(self, channel: u8) -> String {
        match self {
            What::Note(n) => format!("/midi/{channel}/note/{n}"),
            What::Control(n) => format!("/midi/{channel}/control/{n}"),
            What::Pitch => format!("/midi/{channel}/pitch"),
            What::Program => format!("/midi/{channel}/program"),
        }
    }

    /// The channel and what an address names.
    pub fn of(address: &str) -> Option<(u8, What)> {
        let mut parts = address.strip_prefix("/midi/")?.split('/');
        let channel = parts.next()?.parse::<u8>().ok().filter(|c| (1..=16).contains(c))?;
        let kind = parts.next()?;
        let number = parts.next().map(|n| n.parse::<u8>().ok().filter(|n| *n < 128));
        let what = match (kind, number) {
            ("note", Some(Some(n))) => What::Note(n),
            ("control", Some(Some(n))) => What::Control(n),
            ("pitch", None) => What::Pitch,
            ("program", None) => What::Program,
            _ => return None,
        };
        parts.next().is_none().then_some((channel, what))
    }
}

/// What a device said; none: nothing of those (its clock, a button's pressure).
pub fn read(bytes: [u8; 3]) -> Option<Moved> {
    let [status, a, b] = bytes;
    let (a, b) = (a & 0x7f, b & 0x7f);
    let (what, value) = match status & 0xf0 {
        0x80 => (What::Note(a), 0),
        0x90 => (What::Note(a), u16::from(b)),
        0xb0 => (What::Control(a), u16::from(b)),
        0xc0 => (What::Program, u16::from(a)),
        0xe0 => (What::Pitch, u16::from(b) << 7 | u16::from(a)),
        _ => return None,
    };
    Some(Moved { channel: (status & 0x0f) + 1, what, value })
}

/// How many of its three bytes a message has.
fn long(status: u8) -> usize {
    match status {
        0xc0..=0xdf | 0xf1 | 0xf3 => 2,
        0xf6.. => 1,
        _ => 3,
    }
}

/// The messages a route may take of what a device said: by its name here, and by its bytes.
pub fn as_osc(bytes: [u8; 3]) -> Vec<OscMessage> {
    // A device's clock and its sign of life, many times a second, are nothing anyone did.
    if bytes[0] >= 0xf8 {
        return Vec::new();
    }
    let raw = OscMessage { addr: RAW.into(), args: bytes[..long(bytes[0])].iter().map(|b| OscType::Int(i32::from(*b))).collect() };
    read(bytes).map(|m| OscMessage { addr: m.what.address(m.channel), args: vec![OscType::Int(i32::from(m.value))] }).into_iter().chain([raw]).collect()
}

/// The bytes a message is to a device; none: it names nothing of one.
pub fn of_osc(message: &OscMessage) -> Option<[u8; 3]> {
    if message.addr == RAW {
        let mut out = [0u8; 3];
        for (n, arg) in message.args.iter().enumerate() {
            let OscType::Int(b) = arg else { return None };
            *out.get_mut(n)? = u8::try_from(*b).ok()?;
        }
        // Whole messages of a channel only: nothing that sets a device up.
        return ((0x80..0xf0).contains(&out[0]) && message.args.len() == long(out[0]) && out[1] < 128 && out[2] < 128).then_some(out);
    }
    let (channel, what) = What::of(&message.addr)?;
    let most = what.most();
    let value = match message.args.first()? {
        OscType::Bool(b) => if *b { most } else { 0 },
        OscType::Int(i) => (*i).clamp(0, i32::from(most)) as u16,
        OscType::Float(f) if f.is_finite() => f.round().clamp(0.0, f32::from(most)) as u16,
        OscType::Double(d) if d.is_finite() => d.round().clamp(0.0, f64::from(most)) as u16,
        OscType::Long(l) => (*l).clamp(0, i64::from(most)) as u16,
        _ => return None,
    };
    let (ch, low) = (channel - 1, value as u8 & 0x7f);
    Some(match what {
        What::Note(n) if value == 0 => [0x80 | ch, n, 0],
        What::Note(n) => [0x90 | ch, n, low],
        What::Control(n) => [0xb0 | ch, n, low],
        What::Program => [0xc0 | ch, low, 0],
        What::Pitch => [0xe0 | ch, low, (value >> 7) as u8],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_device_says_has_an_address_and_goes_back_as_the_same_bytes() {
        for (bytes, address, value) in [
            ([0x90, 60, 100], "/midi/1/note/60", 100),
            ([0x90, 60, 0], "/midi/1/note/60", 0),
            ([0x8f, 60, 64], "/midi/16/note/60", 0),
            ([0xb2, 7, 127], "/midi/3/control/7", 127),
            ([0xc0, 5, 0], "/midi/1/program", 5),
            ([0xe0, 0, 64], "/midi/1/pitch", 8_192),
        ] {
            let all = as_osc(bytes);
            assert_eq!((all[0].addr.as_str(), &all[0].args), (address, &vec![OscType::Int(value)]));
            assert_eq!(all[1].addr, RAW);
            let back = of_osc(&all[0]).unwrap();
            assert_eq!(read(back), read(bytes), "{address}");
            assert_eq!(of_osc(&all[1]), Some(bytes), "its own bytes");
        }
        assert_eq!(as_osc([0xc0, 5, 0])[1].args.len(), 2, "a program has no third byte");
        assert!(as_osc([0xf8, 0, 0]).is_empty() && as_osc([0xfe, 0, 0]).is_empty(), "a clock");
        assert_eq!(read([0xd0, 5, 0]), None, "pressure has no name here");
        assert_eq!(as_osc([0xd0, 5, 0]).len(), 1, "but its bytes");
    }

    #[test]
    fn a_value_of_any_kind_fits_a_device() {
        let of = |addr: &str, v: OscType| of_osc(&OscMessage { addr: addr.into(), args: vec![v] });
        assert_eq!(of("/midi/1/note/60", OscType::Bool(true)), Some([0x90, 60, 127]));
        assert_eq!(of("/midi/1/note/60", OscType::Float(0.2)), Some([0x80, 60, 0]));
        assert_eq!(of("/midi/2/control/7", OscType::Int(900)), Some([0xb1, 7, 127]));
        assert_eq!(of("/midi/2/control/7", OscType::Float(-3.0)), Some([0xb1, 7, 0]));
        assert_eq!(of("/midi/1/pitch", OscType::Int(16_383)), Some([0xe0, 127, 127]));
        for (addr, v) in [("/midi/0/note/60", 1), ("/midi/17/note/60", 1), ("/midi/1/note/128", 1), ("/midi/1/note", 1), ("/midi/1/pitch/4", 1), ("/midi/1/x/4", 1), ("/other", 1)] {
            assert_eq!(of(addr, OscType::Int(v)), None, "{addr}");
        }
        assert_eq!(of("/midi/1/note/60", OscType::String("a".into())), None);
        let raw = |all: &[i32]| of_osc(&OscMessage { addr: RAW.into(), args: all.iter().map(|b| OscType::Int(*b)).collect() });
        assert_eq!(raw(&[0xf0, 1, 2]), None, "nothing that sets a device up");
        assert_eq!(raw(&[0x90, 60]), None, "half a message");
        assert_eq!(raw(&[0x90, 200, 1]), None);
        assert_eq!(raw(&[0x90, 1, 2, 3]), None);
    }
}
