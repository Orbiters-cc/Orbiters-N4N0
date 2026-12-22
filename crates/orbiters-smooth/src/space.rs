//! The memory the overlay and the driver share to line two tracking systems up: the driver answers with every device's pose as
//! its own system gives it, the overlay with where the second system's space lies and which devices are its.
//!
//! Apart from smoothing's [`crate::ControlBlock`], whose layout is full and whose owner is another process. The driver moves
//! nothing while the process that wrote it is not running: whatever happens to the overlay, tracking is SteamVR's own again.

use crate::calibrate::{Rigid, Seen};
use crate::MAX_DEVICES;
use std::sync::atomic::{fence, AtomicU32, AtomicU64, Ordering};

pub const SPACE_NAME: &str = r"Local\OrbitersSpaceV1";
/// "OSPC".
const MAGIC: u32 = u32::from_le_bytes(*b"OSPC");
const VERSION: u32 = 1;

#[repr(C)]
struct Placed {
    q: [AtomicU64; 4],
    t: [AtomicU64; 3],
}

impl Placed {
    fn load(&self) -> Rigid {
        let read = |c: &AtomicU64| f64::from_bits(c.load(Ordering::Relaxed));
        Rigid { q: std::array::from_fn(|i| read(&self.q[i])), t: std::array::from_fn(|i| read(&self.t[i])) }
    }
    fn store(&self, r: &Rigid) {
        for (cell, v) in self.q.iter().chain(&self.t).zip(r.q.iter().chain(&r.t)) {
            cell.store(v.to_bits(), Ordering::Relaxed);
        }
    }
}

#[repr(C)]
struct Put {
    /// One bit a device index.
    devices: AtomicU64,
    place: Placed,
}

#[repr(C)]
struct Raw {
    /// Odd while the driver writes this device.
    sequence: AtomicU32,
    valid: AtomicU32,
    at_us: AtomicU64,
    place: Placed,
}

/// Every field an atomic; the layout is the same in both processes. Zeroed memory asks for nothing.
#[repr(C, align(64))]
pub struct SpaceBlock {
    magic: AtomicU32,
    version: AtomicU32,
    size: AtomicU32,
    /// The process whose exit ends it.
    pub owner_pid: AtomicU32,
    /// The driver is to say where devices are (1).
    pub looking: AtomicU32,
    /// Complete publications: the low bit is the slot to read.
    put_sequence: AtomicU32,
    pub driver_tick_ms: AtomicU64,
    puts: [Put; 2],
    raws: [Raw; MAX_DEVICES],
}

impl SpaceBlock {
    pub fn is_valid(&self) -> bool {
        self.magic.load(Ordering::Acquire) == MAGIC
            && self.version.load(Ordering::Relaxed) == VERSION
            && self.size.load(Ordering::Relaxed) as usize == std::mem::size_of::<Self>()
    }

    /// Where `devices` go, or nothing for none. One writer.
    pub fn put(&self, devices: u64, place: &Rigid) {
        let (devices, place) = if place.finite() { (devices, *place) } else { (0, Rigid::IDENTITY) };
        let next = self.put_sequence.load(Ordering::Relaxed).wrapping_add(1);
        let slot = &self.puts[(next & 1) as usize];
        fence(Ordering::Release);
        slot.devices.store(devices, Ordering::Relaxed);
        slot.place.store(&place);
        self.put_sequence.store(next, Ordering::Release);
    }

    /// Something is to be moved.
    pub fn moves_any(&self) -> bool {
        self.puts[(self.put_sequence.load(Ordering::Acquire) & 1) as usize].devices.load(Ordering::Relaxed) != 0
    }

    /// Where `device` goes, for the driver: the last complete publication, never a wait on a writer that stopped halfway.
    pub fn place_of(&self, device: u32) -> Option<Rigid> {
        for _ in 0..8 {
            let sequence = self.put_sequence.load(Ordering::Acquire);
            let slot = &self.puts[(sequence & 1) as usize];
            let devices = slot.devices.load(Ordering::Relaxed);
            let place = slot.place.load();
            fence(Ordering::Acquire);
            if self.put_sequence.load(Ordering::Relaxed) == sequence {
                return (device < 64 && devices & (1 << device) != 0 && place.finite()).then_some(place);
            }
        }
        None
    }

    /// The driver saw `device` at `place`, `None` where its system lost it.
    pub fn saw(&self, device: u32, place: Option<&Rigid>, at_us: u64) {
        let Some(raw) = self.raws.get(device as usize) else { return };
        let sequence = raw.sequence.load(Ordering::Relaxed);
        // Two threads with one device: the second passes.
        if sequence & 1 != 0 || raw.sequence.compare_exchange(sequence, sequence.wrapping_add(1), Ordering::Acquire, Ordering::Relaxed).is_err() {
            return;
        }
        fence(Ordering::Release);
        raw.valid.store(u32::from(place.is_some_and(Rigid::finite)), Ordering::Relaxed);
        raw.at_us.store(at_us, Ordering::Relaxed);
        if let Some(place) = place {
            raw.place.store(place);
        }
        raw.sequence.store(sequence.wrapping_add(2), Ordering::Release);
    }

    /// Where the driver last saw `device`, in its own system's space.
    pub fn seen(&self, device: u32) -> Option<Seen> {
        let raw = self.raws.get(device as usize)?;
        for _ in 0..8 {
            let sequence = raw.sequence.load(Ordering::Acquire);
            if sequence & 1 != 0 {
                std::hint::spin_loop();
                continue;
            }
            let (valid, at, pose) = (raw.valid.load(Ordering::Relaxed), raw.at_us.load(Ordering::Relaxed), raw.place.load());
            fence(Ordering::Acquire);
            if raw.sequence.load(Ordering::Relaxed) == sequence {
                return (valid != 0 && pose.finite()).then_some(Seen { at: at as f64 * 1e-6, pose });
            }
        }
        None
    }
}

/// The overlay's side. Dropping it puts every device back.
#[cfg(windows)]
pub struct SpaceLink {
    mapping: crate::control::Shared<SpaceBlock>,
}

#[cfg(windows)]
impl SpaceLink {
    pub fn open() -> std::io::Result<Self> {
        Self::open_named(SPACE_NAME)
    }

    /// [`SpaceLink::open`] under another name (tests).
    pub fn open_named(name: &str) -> std::io::Result<Self> {
        let mapping = crate::control::Shared::<SpaceBlock>::create(name)?;
        let block = mapping.block();
        // What another process left: nothing of it holds.
        block.put(0, &Rigid::IDENTITY);
        block.looking.store(0, Ordering::Relaxed);
        block.version.store(VERSION, Ordering::Relaxed);
        block.size.store(std::mem::size_of::<SpaceBlock>() as u32, Ordering::Relaxed);
        block.owner_pid.store(crate::win::current_pid(), Ordering::Release);
        block.magic.store(MAGIC, Ordering::Release);
        Ok(Self { mapping })
    }

    pub fn block(&self) -> &SpaceBlock {
        self.mapping.block()
    }

    /// The driver of this SteamVR session knows how: false from one older than this, until SteamVR starts again.
    pub fn driver(&self) -> bool {
        let tick = self.block().driver_tick_ms.load(Ordering::Acquire);
        tick != 0 && crate::win::tick_ms().saturating_sub(tick) <= crate::HEARTBEAT_TIMEOUT_MS
    }

    pub fn look(&self, on: bool) {
        self.block().looking.store(u32::from(on), Ordering::Release);
    }
}

#[cfg(windows)]
impl Drop for SpaceLink {
    fn drop(&mut self) {
        self.look(false);
        self.block().put(0, &Rigid::IDENTITY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calibrate::exp;

    fn block() -> Box<SpaceBlock> {
        // SAFETY: atomics only, zero is a value of each.
        unsafe { Box::new(std::mem::zeroed()) }
    }

    #[test]
    fn only_the_devices_named_move_and_nonsense_moves_none() {
        let b = block();
        assert!(b.place_of(0).is_none() && !b.moves_any(), "new memory asks for nothing");
        let place = Rigid { q: exp([0.0, 1.0, 0.0]), t: [1.0, 2.0, 3.0] };
        b.put(1 << 5 | 1 << 63, &place);
        assert_eq!((b.place_of(5), b.place_of(63)), (Some(place), Some(place)));
        assert_eq!((b.place_of(0), b.place_of(64)), (None, None));
        assert!(b.moves_any());
        b.put(1 << 5, &Rigid { t: [f64::NAN; 3], ..place });
        assert_eq!(b.place_of(5), None);
        b.put(1 << 5, &place);
        b.put(0, &Rigid::IDENTITY);
        assert!(b.place_of(5).is_none() && !b.moves_any());
    }

    #[test]
    fn a_device_reads_as_it_was_last_seen_and_not_at_all_once_lost() {
        let b = block();
        assert!(b.seen(3).is_none());
        let place = Rigid { q: exp([0.2, 0.0, 0.0]), t: [0.5, 1.0, 0.0] };
        b.saw(3, Some(&place), 2_500_000);
        let seen = b.seen(3).unwrap();
        assert_eq!((seen.at, seen.pose), (2.5, place));
        b.saw(3, None, 2_600_000);
        assert!(b.seen(3).is_none() && b.seen(64).is_none());
    }

    #[test]
    fn a_reader_beside_a_busy_writer_never_gets_half_of_two() {
        let b = block();
        let done = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                for i in 0..200_000u32 {
                    let place = Rigid { t: [f64::from(i); 3], ..Rigid::IDENTITY };
                    b.put(1, &place);
                    b.saw(1, Some(&place), u64::from(i));
                }
                done.store(true, Ordering::Release);
            });
            while !done.load(Ordering::Acquire) {
                for p in [b.place_of(0), b.seen(1).map(|s| s.pose)].into_iter().flatten() {
                    assert!(p.t[0] == p.t[1] && p.t[1] == p.t[2], "{:?}", p.t);
                }
            }
        });
    }
}
