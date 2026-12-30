//! The other end of the memory, as `vrhost` has it: for tests, and for pictures of what the headset gets.

use super::file::{Event, Frame, Hand, Map, Place, Quad, Sample, CONNECTED, EVENTS, FRAMES, NO_QUAD, SAMPLES, SHOWN, WORN};
use super::file::{now_ns, DOWN, UP};
use std::cell::Cell;
use std::io;
use std::sync::atomic::{fence, AtomicU64, Ordering};

pub struct Host {
    map: Map,
    held: Cell<[Hand; 2]>,
}

impl Host {
    /// Begins as a new `vrhost` does: a headset that is worn, nothing read, both controllers awake.
    pub fn open(name: &str) -> io::Result<Self> {
        let host = Self { map: Map::open(name)?, held: Cell::new([Hand { active: 1, on: NO_QUAD, ..Default::default() }; 2]) };
        let shared = host.map.shared();
        shared.reading.iter().chain(&shared.refused).for_each(|r| r.store(0, Ordering::SeqCst));
        shared.seen_seq.store(0, Ordering::SeqCst);
        shared.step_ns.store(1_000_000_000 / 72, Ordering::Relaxed);
        // SAFETY: the host's own fields, inside the mapping. (A Quest's, about: 32 mm to each side, and each eye's left, right, up and down in radians.)
        unsafe {
            let at = host.map.at();
            (&raw mut (*at).eye_px).write_volatile([2064, 2208]);
            (&raw mut (*at).eye).write_volatile([-0.032, 0.032].map(|x| Place { p: [x, 0.0, 0.0], ..Default::default() }));
            (&raw mut (*at).fov).write_volatile([[-0.94, 0.7, 0.77, -0.96], [-0.7, 0.94, 0.77, -0.96]]);
        }
        shared.headset.store(CONNECTED | WORN, Ordering::Release);
        host.beat();
        host.hand(0, |_| {});
        host.hand(1, |_| {});
        Ok(host)
    }

    pub fn beat(&self) {
        self.map.shared().beat_ns.store(now_ns(), Ordering::Release);
    }

    /// No sign of life any more.
    pub fn dies(&self) {
        self.map.shared().beat_ns.store(1, Ordering::Release);
    }

    pub fn headset(&self, flags: u32) {
        self.map.shared().headset.store(flags, Ordering::Release);
    }

    /// The list as it stands, the buffers it names marked as read from now on; what an older list named and this one does not stays marked until [`Host::done`].
    pub fn look(&self) -> Vec<Quad> {
        let shared = self.map.shared();
        loop {
            let seq = shared.quads_seq.load(Ordering::Acquire);
            // SAFETY: numbers alone; a list written meanwhile is thrown away by its number.
            let quads = unsafe { (&raw const shared.quad).read_volatile() };
            fence(Ordering::Acquire);
            for (quad, reading) in quads.iter().zip(&shared.reading).filter(|(quad, _)| quad.flags & SHOWN != 0 && quad.latest != 0) {
                reading.fetch_or(1 << (quad.latest & 0xff), Ordering::SeqCst);
            }
            if seq % 2 == 0 && shared.quads_seq.load(Ordering::SeqCst) == seq {
                shared.seen_seq.store(seq, Ordering::SeqCst);
                return quads.to_vec();
            }
            std::hint::spin_loop();
        }
    }

    /// The graphics card is done with buffer `buffer` of quad `quad`.
    pub fn done(&self, quad: usize, buffer: usize) {
        self.map.shared().reading[quad].fetch_and(!(1 << buffer), Ordering::SeqCst);
    }

    /// The picture a quad names, with no room between its rows; none where its numbers are wrong.
    pub fn picture(&self, quad: &Quad) -> Option<Vec<u8>> {
        let picture = quad.picture.get((quad.latest & 0xff) as usize).filter(|_| quad.latest != 0)?;
        let row = picture.width as usize * 4;
        let mut out = Vec::with_capacity(row * picture.height as usize);
        for y in 0..u64::from(picture.height) {
            let from = self.map.bytes(picture.offset + y * u64::from(picture.stride), row as u64)?;
            // SAFETY: inside the pool (`bytes`); a stand-in reads what it holds by `look`.
            out.extend_from_slice(unsafe { std::slice::from_raw_parts(from, row) });
        }
        Some(out)
    }

    pub fn taken(&self) -> [u32; 2] {
        std::array::from_fn(|hand| self.map.shared().take[hand].load(Ordering::Acquire))
    }

    pub fn recentred(&self) -> u32 {
        self.map.shared().recenter.load(Ordering::Acquire)
    }

    fn add<T>(count: &AtomicU64, ring: *mut T, len: u64, what: T) {
        let n = count.load(Ordering::Relaxed) + 1;
        // SAFETY: the host's own ring, inside the mapping.
        unsafe { ring.add((n % len) as usize).write_volatile(what) };
        count.store(n, Ordering::Release);
    }

    pub fn sample(&self, sample: Sample) {
        // SAFETY: a place inside the mapping, not read here.
        Self::add(&self.map.shared().samples, unsafe { (&raw mut (*self.map.at()).sample).cast() }, SAMPLES, sample);
    }

    pub fn frame(&self, frame: Frame) {
        // SAFETY: as above.
        Self::add(&self.map.shared().frames, unsafe { (&raw mut (*self.map.at()).frame).cast() }, FRAMES, frame);
    }

    pub fn hand(&self, hand: usize, change: impl FnOnce(&mut Hand)) {
        let mut held = self.held.get();
        change(&mut held[hand]);
        self.held.set(held);
        let shared = self.map.shared();
        shared.hands_seq.fetch_add(1, Ordering::AcqRel);
        // SAFETY: the host's own field, inside the mapping.
        unsafe { (&raw mut (*self.map.at()).hand[hand]).write_volatile(held[hand]) };
        shared.hands_seq.fetch_add(1, Ordering::Release);
    }

    pub fn event(&self, event: Event) {
        // SAFETY: as in `sample`.
        Self::add(&self.map.shared().events, unsafe { (&raw mut (*self.map.at()).event).cast() }, EVENTS, event);
    }

    /// A control goes down or up, on whatever the hand points at: the hand's state first, then the event.
    pub fn press(&self, hand: usize, button: u32, down: bool) {
        self.hand(hand, |h| h.held = if down { h.held | 1 << button } else { h.held & !(1 << button) });
        let Hand { on, u, v, .. } = self.held.get()[hand];
        self.event(Event { at_ns: now_ns() as i64, kind: if down { DOWN } else { UP }, hand: hand as u32, button, quad: on, u, v });
    }
}
