//! What an H.264 video says of itself before its pictures (its sequence header, SPS): enough of it to tell whether pictures of two
//! encoders go into one file, and to add how the colours are meant.

/// Whether pictures made with one H.264 header (SPS and PPS, Annex B) can be read with the other: the same but for what is only told about
/// them (level, colours, timing). False for what is not understood.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn same_pictures(a: &[u8], b: &[u8]) -> bool {
    /// What the pictures are read by: the numbers of the SPS up to its picture's edges, and the PPS as they are.
    fn read_by(header: &[u8]) -> Option<(Vec<u32>, Vec<Vec<u8>>)> {
        let starts: Vec<usize> = (0..header.len().saturating_sub(3)).filter(|&i| header[i..i + 3] == [0, 0, 1]).map(|i| i + 3).collect();
        let (mut sps, mut pps) = (None, Vec::new());
        for (n, &at) in starts.iter().enumerate() {
            let mut unit = &header[at..starts.get(n + 1).map_or(header.len(), |next| next - 3)];
            while let [rest @ .., 0] = unit {
                unit = rest;
            }
            match unit.first()? & 0x1F {
                7 if sps.is_none() => sps = Some(numbers(&mut Bits::of(unit.get(1..)?))?),
                8 => pps.push(unit.to_vec()),
                _ => return None,
            }
        }
        sps.filter(|_| !pps.is_empty()).map(|sps| (sps, pps))
    }
    !a.is_empty() && (a == b || read_by(a).is_some_and(|a| read_by(b) == Some(a)))
}

/// `sps` (its first byte included, as an MP4 keeps it) with the colours said: BT.709, not the full range, which is what every encoder here is
/// given. Windows' own encoder leaves it out, and what plays the video then takes one under 720 lines for BT.601: its green too light, its
/// red too dark, and more so in each copy. None where the colours are said already, or for what is not understood.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn with_hd_colours(sps: &[u8]) -> Option<Vec<u8>> {
    let (&first, body) = sps.split_first().filter(|(first, _)| **first & 0x1F == 7)?;
    let mut bits = Bits::of(body);
    numbers(&mut bits)?;
    // One bit for a picture format, three for its number, one for the range, then the three numbers: all of them said.
    const COLOURS: [(u32, u32); 5] = [(5, 3), (0, 1), (1, 1), (0x0001_0101, 24), (0, 0)];
    let mut out = Out::default();
    let more_at = bits.at;
    let copy = |out: &mut Out, from: usize, to: usize| (from..to).try_for_each(|at| Some(out.put(bit_at(&bits.bytes, at)?, 1)));
    let end = bits.end()?;
    let mut read = Bits { bytes: bits.bytes.clone(), at: more_at };
    if read.bit()? == 0 {
        // Nothing more is said yet: the colours, and no to each of the rest.
        copy(&mut out, 0, more_at)?;
        [(1, 1), (0, 2), (1, 1)].into_iter().chain(COLOURS).chain([(0, 6)]).for_each(|(v, n)| out.put(v, n));
    } else {
        if read.bit()? == 1 && read.many(8)? == 255 {
            read.many(32)?;
        }
        if read.bit()? == 1 {
            read.bit()?;
        }
        let said_at = read.at;
        if read.bit()? == 1 {
            read.many(4)?;
            if read.bit()? == 1 {
                return None;
            }
        }
        copy(&mut out, 0, said_at)?;
        [(1, 1)].into_iter().chain(COLOURS).for_each(|(v, n)| out.put(v, n));
        copy(&mut out, read.at, end)?;
    }
    out.put(1, 1);
    let mut sps = vec![first];
    for b in out.bytes {
        // No start may be seen in the middle.
        if b <= 3 && sps.ends_with(&[0, 0]) {
            sps.push(3);
        }
        sps.push(b);
    }
    Some(sps)
}

/// The numbers of an SPS, without what is only told of the pictures; `bits` is left where that begins.
fn numbers(bits: &mut Bits) -> Option<Vec<u32>> {
    let mut out = vec![u32::from(*bits.bytes.first()?)];
    bits.at = 24; // the profile, its limits, the level
    out.push(bits.number()?); // its own number
    match out[0] {
        66 | 77 | 88 => {}
        100 | 110 | 122 => {
            let colours = bits.number()?;
            out.extend([colours, bits.number()?, bits.number()?, bits.bit()?]);
            // Tables of its own, or three planes apart: not read here.
            if colours == 3 || bits.bit()? == 1 {
                return None;
            }
        }
        _ => return None,
    }
    out.push(bits.number()?); // the length of a picture's number
    let order = bits.number()?;
    out.push(order);
    match order {
        0 => out.push(bits.number()?),
        2 => {}
        _ => return None,
    }
    out.extend([bits.number()?, bits.bit()?, bits.number()?, bits.number()?]); // pictures kept, gaps, width, height
    let whole = bits.bit()?;
    out.extend([whole, if whole == 0 { bits.bit()? } else { 0 }, bits.bit()?]);
    if bits.bit()? == 1 {
        for _ in 0..4 {
            out.push(bits.number()?);
        }
    }
    Some(out)
}

fn bit_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(bytes.get(at / 8)? >> (7 - at % 8) & 1))
}

struct Bits {
    bytes: Vec<u8>,
    at: usize,
}

impl Bits {
    fn of(unit: &[u8]) -> Self {
        // A 3 after two zeros is only there so that no start is seen in the middle.
        let mut bytes = Vec::with_capacity(unit.len());
        let mut zeros = 0;
        for &b in unit {
            if b == 3 && zeros >= 2 {
                zeros = 0;
                continue;
            }
            zeros = if b == 0 { zeros + 1 } else { 0 };
            bytes.push(b);
        }
        Self { bytes, at: 0 }
    }

    fn bit(&mut self) -> Option<u32> {
        let bit = bit_at(&self.bytes, self.at)?;
        self.at += 1;
        Some(bit)
    }

    fn many(&mut self, count: u32) -> Option<u32> {
        (0..count).try_fold(0u32, |v, _| Some(v << 1 | self.bit()?))
    }

    fn number(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        (0..zeros).try_fold(1u32, |v, _| Some(v << 1 | self.bit()?)).map(|v| v - 1)
    }

    /// Where its last bit is, which only ends it.
    fn end(&self) -> Option<usize> {
        (self.at..self.bytes.len() * 8).rev().find(|&at| bit_at(&self.bytes, at) == Some(1))
    }
}

#[derive(Default)]
struct Out {
    bytes: Vec<u8>,
    bits: usize,
}

impl Out {
    fn put(&mut self, value: u32, count: u32) {
        for n in (0..count).rev() {
            if self.bits % 8 == 0 {
                self.bytes.push(0);
            }
            *self.bytes.last_mut().unwrap() |= ((value >> n & 1) as u8) << (7 - self.bits % 8);
            self.bits += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A trim's beginning, made anew, was shown black once the source came from another encoder (batch 1242): the file has one header for both.
    #[test]
    fn two_encoders_pictures_do_not_go_under_one_header() {
        let unit = |hex: &str| [vec![0, 0, 1], (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect::<Vec<u8>>()].concat();
        let header = |sps: &str, pps: &str| [unit(sps), unit(pps)].concat();
        // The graphics card's encoder, asked with and without colours: only what is told of the pictures differs.
        let (card, plain) = (header("674d401e95a0280bfe5c05a808080a000007d00001d4c01e384d40", "68ee3c80"), header("674d401e95a0280bfe5c04400000fa00003a9803c709a8", "68ee3c80"));
        assert_ne!(card, plain);
        assert!(same_pictures(&card, &card) && same_pictures(&card, &plain) && same_pictures(&plain, &card));
        // Windows' own encoder (the picture's numbers written in another way), another size, nothing, half a header.
        assert!(!same_pictures(&card, &header("674d401e95a0280bfe5c04400000fa00003a9803c709a8", "68ce3c80")));
        assert!(!same_pictures(&card, &header("674d401f95a014016ec05a808080a000007d00001d4c01e38554", "68ee3c80")));
        assert!(!same_pictures(&[], &[]) && !same_pictures(&card, &[]) && !same_pictures(&card, &card[..12]) && !same_pictures(&card[..9], &card[..11]));
    }

    /// Where the graphics card's encoder leaves the colours out, they are put just where it puts them itself. Said already, or not a header
    /// that is understood: left alone.
    #[test]
    fn colours_are_said_as_an_encoder_says_them() {
        let bytes = |hex: &str| (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect::<Vec<u8>>();
        let (said, unsaid) = (bytes("674d401e95a0280bfe5c05a808080a000007d00001d4c01e384d40"), bytes("674d401e95a0280bfe5c04400000fa00003a9803c709a8"));
        assert_eq!(with_hd_colours(&unsaid), Some(said.clone()));
        assert_eq!(with_hd_colours(&said), None);
        for broken in [&unsaid[..0], &unsaid[..1], &unsaid[..8], &bytes("68ee3c80")] {
            assert_eq!(with_hd_colours(broken), None, "{broken:02x?}");
        }
    }
}
