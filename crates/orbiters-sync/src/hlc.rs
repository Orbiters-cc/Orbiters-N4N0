//! A hybrid logical clock: wall-clock milliseconds, a counter for events within one millisecond or behind a clock seen from
//! another device, and the device id as the last tie-break. Written `"<ms:013>-<counter:04>-<device>"` so that text order is
//! time order for the next three centuries; compared as (ms, counter, device).

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::cmp::Ordering;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Hlc {
    pub ms: u64,
    pub counter: u32,
    pub device: String,
}

impl Ord for Hlc {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.ms, self.counter, &self.device).cmp(&(other.ms, other.counter, &other.device))
    }
}

impl PartialOrd for Hlc {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl std::fmt::Display for Hlc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:013}-{:04}-{}", self.ms, self.counter, self.device)
    }
}

impl std::str::FromStr for Hlc {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> anyhow::Result<Self> {
        let mut parts = text.splitn(3, '-');
        let ms = parts.next().ok_or_else(|| anyhow::anyhow!("no time"))?.parse()?;
        let counter = parts.next().ok_or_else(|| anyhow::anyhow!("no counter"))?.parse()?;
        let device = parts.next().ok_or_else(|| anyhow::anyhow!("no device"))?.to_string();
        Ok(Self { ms, counter, device })
    }
}

impl Serialize for Hlc {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Hlc {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?.parse().map_err(serde::de::Error::custom)
    }
}

/// How far ahead of this computer's clock a time seen from another device may be and still be followed.
pub const MAX_AHEAD_MS: u64 = 24 * 3600 * 1000;

/// One device's clock: never goes back, and moves past every clock it has seen (within [`MAX_AHEAD_MS`]).
#[derive(Clone, Debug)]
pub struct Clock {
    device: String,
    last: Hlc,
}

impl Clock {
    pub fn new(device: &str) -> Self {
        Self::resume(device, 0, 0)
    }

    /// A clock that goes on from the last time it gave before a restart (review S02: kept with the replica).
    pub fn resume(device: &str, ms: u64, counter: u32) -> Self {
        Self { device: device.to_string(), last: Hlc { ms, counter, device: device.to_string() } }
    }

    /// The last time given or seen (kept between runs).
    pub fn last(&self) -> (u64, u32) {
        (self.last.ms, self.last.counter)
    }

    /// The time of a new event here, at wall-clock `now_ms`.
    pub fn tick(&mut self, now_ms: u64) -> Hlc {
        self.last = if now_ms > self.last.ms {
            Hlc { ms: now_ms, counter: 0, device: self.device.clone() }
        } else if self.last.counter < u32::MAX {
            Hlc { ms: self.last.ms, counter: self.last.counter + 1, device: self.device.clone() }
        } else {
            // The counter is full: the next millisecond (never an overflow).
            Hlc { ms: self.last.ms + 1, counter: 0, device: self.device.clone() }
        };
        self.last.clone()
    }

    /// A time seen from another device: the next tick comes after it. One more than a day ahead of this computer's clock is not
    /// followed (review S02): a device whose clock is far off cannot hold every later change of the others back for years.
    pub fn observe(&mut self, seen: &Hlc, now_ms: u64) {
        if seen.ms > now_ms.saturating_add(MAX_AHEAD_MS) {
            return;
        }
        if (seen.ms, seen.counter) > (self.last.ms, self.last.counter) {
            self.last = Hlc { ms: seen.ms, counter: seen.counter, device: self.device.clone() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_never_goes_back_and_passes_what_it_saw() {
        let mut a = Clock::new("A");
        let t1 = a.tick(1000);
        let t2 = a.tick(999);
        assert!(t2 > t1 && t2.ms == 1000 && t2.counter == 1);
        a.observe(&Hlc { ms: 5000, counter: 3, device: "B".into() }, 1000);
        // A time years ahead is not followed.
        a.observe(&Hlc { ms: u64::MAX / 2, counter: 0, device: "C".into() }, 1000);
        let t3 = a.tick(1001);
        assert_eq!((t3.ms, t3.counter), (5000, 4));
        assert_eq!(t3.to_string().parse::<Hlc>().unwrap(), t3);
        // Same time and counter: the device decides, the same way everywhere.
        assert!(Hlc { ms: 1, counter: 0, device: "B".into() } > Hlc { ms: 1, counter: 0, device: "A".into() });
        assert!(Hlc { ms: 2, counter: 0, device: "A".into() }.to_string() > Hlc { ms: 1, counter: 9, device: "Z".into() }.to_string());
    }
}
