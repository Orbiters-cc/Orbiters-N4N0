//! "Keep a copy of everything from my other devices here" (a setting of each device, off by default).
//!
//! Its plan is every picture of the other devices that is not kept here yet, oldest first
//! ([`crate::remote::RemoteStore::oldest`], [`crate::remote::RemoteStore::bytes_missing`]); its whole size is known before
//! anything starts, and it starts only when that fits with the link's margin left free ([`preflight`],
//! AGENTS.md's disk-space rule), checked again right before each item. It runs in the background (metered networks wait,
//! a bandwidth cap, pause and resume: the desktop's runner), copies are kept ("Keep on this device"), and it never deletes
//! anything: a picture deleted on the other device stays here.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preflight {
    Fits,
    /// The free space is not known: nothing starts (the size must be checked, AGENTS.md).
    Unknown,
    /// `needed` bytes (with the margin) and `free` free: nothing starts.
    NoRoom { needed: u64, free: u64 },
}

/// Whether `bytes` fit in `free` with `margin` left.
pub fn preflight(bytes: u64, free: Option<u64>, margin: u64) -> Preflight {
    match free {
        None => Preflight::Unknown,
        Some(free) if free < bytes.saturating_add(margin) => Preflight::NoRoom { needed: bytes.saturating_add(margin), free },
        Some(_) => Preflight::Fits,
    }
}

/// How long to wait after `bytes` were fetched in `took` so that the average stays under `cap` bytes a second.
pub fn pace(bytes: u64, took: std::time::Duration, cap: Option<u64>) -> std::time::Duration {
    let Some(cap) = cap.filter(|c| *c > 0) else { return std::time::Duration::ZERO };
    let should = std::time::Duration::from_secs_f64(bytes as f64 / cap as f64);
    should.saturating_sub(took)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_starts_without_room_or_without_knowing() {
        assert_eq!(preflight(10, Some(100), 50), Preflight::Fits);
        assert_eq!(preflight(60, Some(100), 50), Preflight::NoRoom { needed: 110, free: 100 });
        assert_eq!(preflight(1, None, 0), Preflight::Unknown);
    }

    #[test]
    fn the_pace_holds_the_cap() {
        let wait = pace(10_000_000, std::time::Duration::from_secs(1), Some(5_000_000));
        assert_eq!(wait, std::time::Duration::from_secs(1));
        assert_eq!(pace(1, std::time::Duration::ZERO, None), std::time::Duration::ZERO);
    }
}
