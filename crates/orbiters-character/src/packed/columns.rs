//! Lists of numbers as columns: each number less the one before it, low bytes together, then the higher ones, then deflate. Neighbours
//! in a mesh are close to each other, so most of those bytes are nearly nothing.
use anyhow::{Result, ensure};
use flate2::bufread::ZlibDecoder;
use flate2::write::ZlibEncoder;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};

/// Deflate makes no more than this many bytes of one.
const MOST_OF_ONE: usize = 1032;

#[derive(Default)]
pub struct Out {
    pub bytes: Vec<u8>,
    /// What it comes to once unpacked.
    pub raw: usize,
}

impl Out {
    pub fn put(&mut self, raw: &[u8]) -> Result<()> {
        let mut z = ZlibEncoder::new(vec![], flate2::Compression::new(6));
        z.write_all(raw)?;
        let packed = z.finish()?;
        self.raw += raw.len();
        self.bytes.extend(u32::try_from(packed.len())?.to_le_bytes());
        self.bytes.extend(packed);
        Ok(())
    }
}

/// What came. Whoever reads it knows how long each list must be before it asks for it.
pub struct In<'a>(pub &'a [u8]);

impl In<'_> {
    pub fn number(&mut self) -> Result<usize> {
        let (n, rest) = self.0.split_first_chunk::<4>().ok_or_else(|| anyhow::anyhow!("cut short"))?;
        self.0 = rest;
        Ok(u32::from_le_bytes(*n) as usize)
    }

    /// The next list, of exactly `n` bytes: nothing is set aside for more than the bytes that came can hold.
    pub fn get(&mut self, n: usize) -> Result<Vec<u8>> {
        let long = self.number()?;
        ensure!(long <= self.0.len(), "cut short");
        let (packed, rest) = self.0.split_at(long);
        self.0 = rest;
        ensure!(n <= long.saturating_mul(MOST_OF_ONE), "a list shorter than it says");
        let mut z = ZlibDecoder::new(packed);
        let mut raw = vec![0; n];
        z.read_exact(&mut raw)?;
        // (The end is asked for: it checks the sum too.)
        ensure!(z.read(&mut [0])? == 0 && z.get_ref().is_empty(), "a list longer than it says");
        Ok(raw)
    }
}

fn mask(bytes: usize) -> u32 {
    u32::MAX >> (32 - 8 * bytes)
}
pub fn zig(x: i32) -> u32 {
    ((x << 1) ^ (x >> 31)) as u32
}
pub fn zag(x: u32) -> i32 {
    (x >> 1) as i32 ^ -((x & 1) as i32)
}

/// `rows` of `across` numbers each, `bytes` (1 to 3) bytes a number. `steps`: each less the one above it.
pub fn planes(v: &[u32], across: usize, bytes: usize, steps: bool) -> Vec<u8> {
    let rows = v.len() / across;
    let (mask, spare) = (mask(bytes), 32 - 8 * bytes as u32);
    let mut out = vec![0; rows * across * bytes];
    for c in 0..across {
        let mut before = 0u32;
        for r in 0..rows {
            let mut x = v[r * across + c];
            if steps {
                let step = (x.wrapping_sub(before) << spare) as i32 >> spare;
                before = x;
                x = zig(step) & mask;
            }
            for k in 0..bytes {
                out[(c * bytes + k) * rows + r] = (x >> (8 * k)) as u8;
            }
        }
    }
    out
}

/// The same back. As many numbers as whole rows fit in `b`.
pub fn unplanes(b: &[u8], across: usize, bytes: usize, steps: bool) -> Vec<u32> {
    let rows = b.len() / (across * bytes);
    let mask = mask(bytes);
    let mut v = vec![0; rows * across];
    for c in 0..across {
        let mut before = 0u32;
        for r in 0..rows {
            let mut x = (0..bytes).fold(0, |x, k| x | u32::from(b[(c * bytes + k) * rows + r]) << (8 * k));
            if steps {
                before = before.wrapping_add(zag(x) as u32) & mask;
                x = before;
            }
            v[r * across + c] = x;
        }
    }
    v
}

/// From where to where a list of numbers goes, and how many bytes each takes.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Span {
    pub lo: f32,
    pub hi: f32,
}

impl Span {
    pub fn of(all: impl Iterator<Item = f32>) -> Self {
        let (lo, hi) = all.filter(|x| x.is_finite()).fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), x| (a.min(x), b.max(x)));
        if lo <= hi { Self { lo, hi } } else { Self::default() }
    }
    pub fn long(&self) -> f32 {
        self.hi - self.lo
    }
    pub fn to(&self, x: f32, bytes: usize) -> u32 {
        let (lo, long) = (f64::from(self.lo), f64::from(self.hi) - f64::from(self.lo));
        // (No number at all counts as 0, as near as the span has it.)
        let x = if x.is_finite() { f64::from(x) } else { 0.0 };
        if long > 0.0 { (((x - lo) / long).clamp(0.0, 1.0) * f64::from(mask(bytes))).round() as u32 } else { 0 }
    }
    pub fn from(&self, x: u32, bytes: usize) -> f32 {
        let (lo, long) = (f64::from(self.lo), f64::from(self.hi) - f64::from(self.lo));
        (lo + long * (f64::from(x) / f64::from(mask(bytes)))) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_come_back_whatever_they_step_over() {
        for bytes in 1..=3 {
            let most = mask(bytes);
            let v: Vec<u32> = [0, most, 0, 1, most, most / 2, most / 2 + 1, 7, most - 1, 3, 2, 1].to_vec();
            for steps in [false, true] {
                for across in [1, 3, 4] {
                    assert_eq!(unplanes(&planes(&v, across, bytes, steps), across, bytes, steps), v, "{bytes} {steps} {across}");
                }
            }
        }
    }

    #[test]
    fn a_list_is_exactly_as_long_as_expected_or_refused() {
        let mut out = Out::default();
        out.put(&[7; 5000]).unwrap();
        assert_eq!(In(&out.bytes).get(5000).unwrap(), [7; 5000]);
        assert!(In(&out.bytes).get(4999).is_err() && In(&out.bytes).get(5001).is_err());
        assert!(In(&out.bytes[..out.bytes.len() - 1]).get(5000).is_err());
        // The sum at its end is looked at.
        let last = out.bytes.len() - 1;
        out.bytes[last] ^= 1;
        assert!(In(&out.bytes).get(5000).is_err());
    }
}
