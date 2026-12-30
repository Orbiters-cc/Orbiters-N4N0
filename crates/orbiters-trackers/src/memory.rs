//! The memory N4N0 and the engine share during a game in the headset (`common/vr_overlay.h` version 2 of obelisk-cli, given as `--panel
//! shm:<name>`), as far as trackers need it: the block's place, and the headset and hands of an engine that knows the overlay and no
//! trackers yet. What N4N0 draws in the headset lies in the same memory; whoever makes it, both find it by its name.

use crate::{block, Pose, Quat, Speed, Vec3};
use std::ffi::{c_char, c_int, c_void, CString};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd};
use std::sync::atomic::{fence, AtomicU32, AtomicU64, Ordering::*};

const MAGIC: u32 = 0x4c50_5256; // "VRPL"
const VERSION: u32 = 2;
/// A page of an Apple computer's memory, which the size is a multiple of.
const PAGE: usize = 16384;
/// All before the pictures, and one page for them: the engine wants some room there, also for one that draws none.
const SMALLEST: usize = 65536 + PAGE;
const SAMPLES_AT: usize = 17128;
const RING: usize = 17136;
const SAMPLES: u64 = 128;
const SAMPLE: usize = 248;

const READ_WRITE: c_int = 2;
const NEW: c_int = 0x200 | 0x800;

unsafe extern "C" {
    fn shm_open(name: *const c_char, flags: c_int, ...) -> c_int;
    fn shm_unlink(name: *const c_char) -> c_int;
    fn mmap(at: *mut c_void, length: usize, may: c_int, how: c_int, file: c_int, from: i64) -> *mut c_void;
    fn munmap(at: *mut c_void, length: usize) -> c_int;
    fn clock_gettime_nsec_np(clock: c_int) -> u64;
}

/// Nanoseconds of the clock the engine stamps with: CLOCK_UPTIME_RAW.
pub fn now_ns() -> i64 {
    // SAFETY: a call of the system's library without memory of ours.
    unsafe { clock_gettime_nsec_np(8) as i64 }
}

/// The memory, mapped while this lives.
pub struct Shared {
    at: *mut u8,
    size: usize,
}
// SAFETY: a mapping belongs to no thread, and all that is read or written in it here is atomic.
unsafe impl Send for Shared {}
// SAFETY: as above.
unsafe impl Sync for Shared {}

impl Shared {
    /// The one under `name` (`/n4n0-…`), if it is there and is what the engine knows.
    pub fn open(name: &str) -> io::Result<Self> {
        let shared = Self::map(name, READ_WRITE, None)?;
        let ours = shared.word(0).load(Acquire) == MAGIC && shared.word(4).load(Relaxed) == VERSION;
        ours.then_some(shared).ok_or_else(|| io::ErrorKind::InvalidData.into())
    }

    /// A new one, without a picture. `first` puts in what the engine has to find when it looks: before the memory counts as made.
    pub fn make(name: &str, first: impl FnOnce(&Self)) -> io::Result<Self> {
        let shared = Self::map(name, READ_WRITE | NEW, Some(SMALLEST))?;
        shared.word(4).store(VERSION, Relaxed);
        shared.long(8).store(SMALLEST as u64, Relaxed);
        first(&shared);
        shared.word(0).store(MAGIC, Release);
        Ok(shared)
    }

    /// Whoever has it keeps it to their own end; nobody finds it any more.
    pub fn unlink(name: &str) {
        if let Ok(name) = CString::new(name) {
            // SAFETY: the text lives through the call.
            unsafe { shm_unlink(name.as_ptr()) };
        }
    }

    fn map(name: &str, flags: c_int, size: Option<usize>) -> io::Result<Self> {
        let name = CString::new(name)?;
        // SAFETY: the text lives through the call.
        let file = unsafe { shm_open(name.as_ptr(), flags, 0o600 as c_int) };
        if file < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a file number of ours alone, closed with this.
        let file = unsafe { File::from_raw_fd(file) };
        if let Some(size) = size {
            file.set_len(size as u64)?;
        }
        // (Shared memory is not a file one can seek in: its size is asked for.)
        let size = file.metadata()?.len() as usize;
        if size < block::NEEDED {
            return Err(io::ErrorKind::InvalidData.into());
        }
        // SAFETY: a new mapping wherever the system likes, looked at before it is used.
        match unsafe { mmap(std::ptr::null_mut(), size, 3, 1, file.as_raw_fd(), 0) } {
            at if at as isize == -1 => Err(io::Error::last_os_error()),
            at => Ok(Self { at: at.cast(), size }),
        }
    }

    /// Where [`block::Block`] and [`block::Received`] are to be made: aligned, big enough, and there while this lives.
    pub fn start(&self) -> *mut u8 {
        self.at
    }

    fn word(&self, at: usize) -> &AtomicU32 {
        debug_assert!(at % 4 == 0 && at < block::NEEDED);
        // SAFETY: inside the mapping (its size was looked at), aligned, and touched atomically alone.
        unsafe { &*self.at.add(at).cast() }
    }
    fn long(&self, at: usize) -> &AtomicU64 {
        debug_assert!(at % 8 == 0 && at < block::NEEDED);
        // SAFETY: as above.
        unsafe { &*self.at.add(at).cast() }
    }

    /// The newest headset and hands after number `seen`, from an engine that names `overlay` alone: with its number. They are those a game
    /// would be given for that moment, and good enough to stand a body under.
    pub fn sample(&self, seen: u64) -> Option<(u64, Sample)> {
        loop {
            let count = self.long(SAMPLES_AT).load(Acquire);
            if count == 0 || count == seen {
                return None;
            }
            let at = RING + (count % SAMPLES) as usize * SAMPLE;
            let words: [u64; SAMPLE / 8] = std::array::from_fn(|n| self.long(at + 8 * n).load(Relaxed));
            fence(Acquire);
            if self.long(SAMPLES_AT).load(Relaxed).wrapping_sub(count) < SAMPLES - 1 {
                return Some((count, sample(&words)));
            }
        }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: mapped by us with this size, and nobody has it any more.
        unsafe { munmap(self.at.cast(), self.size) };
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub head: Option<Pose>,
    pub hands: [Option<Pose>; 2],
}

fn sample(words: &[u64; SAMPLE / 8]) -> Sample {
    let float = |at: usize| f32::from_bits((words[at / 8] >> (8 * (at % 8))) as u32);
    let three = |at: usize| Vec3::new(float(at), float(at + 4), float(at + 8));
    let (at_ns, valid) = (words[0] as i64, words[1] as u32);
    // (Head, both grips, both aims: 32 bytes each. The speeds are the head's and the hands'.)
    let pose = |who: usize| {
        let at = 16 + 32 * who;
        let turn = Quat::from_xyzw(float(at), float(at + 4), float(at + 8), float(at + 12));
        let speed = (valid & 16 << who != 0).then(|| Speed { linear: three(176 + 12 * who), angular: three(212 + 12 * who) });
        Some(Pose { at_ns, place: three(at + 16), turn, speed }).filter(|p| valid & 1 << who != 0 && p.sound())
    };
    Sample { head: pose(0), hands: [pose(1), pose(2)] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{block::Block, Part, Source, State, Tracker};

    /// What a service that starts again finds of a running game: the same memory, with each tracker still in its place.
    #[test]
    fn a_running_games_memory_is_found_again() {
        let name = format!("/n4n0-test-{}", std::process::id());
        let tracker = |serial: &str| Tracker { serial: serial.into(), name: None, source: Source::Slime, part: Some(Part::Hip), state: State::Good, battery: None, pose: None };
        let mut first = None;
        // SAFETY: the memory is dropped after the block in this test.
        let made = Shared::make(&name, |m| first = Some(unsafe { Block::over(m.start()) })).unwrap();
        assert!(Shared::make(&name, |_| ()).is_err(), "never over one that is there");
        first.unwrap().write(&[&tracker("a"), &tracker("b")]);
        let found = Shared::open(&name).unwrap();
        // SAFETY: as above.
        let mut again = unsafe { Block::again(found.start()) }.unwrap();
        again.write(&[&tracker("b"), &tracker("c")]);
        let serial = |slot: usize| made.long(block::AT + 64 + slot * block::SLOT + 8).load(Relaxed) as u8;
        assert_eq!([serial(0), serial(1), serial(2)], [b'a', b'b', b'c']);

        assert_eq!(made.sample(0), None);
        // The first one, as the engine writes it: the left hand alone, 1.5 m up, not turned.
        let at = RING + SAMPLE;
        for (n, v) in [(0, 77), (8, 2), (48 + 8, u64::from(1f32.to_bits()) << 32), (48 + 16, u64::from(1.5f32.to_bits()) << 32)] {
            made.long(at + n).store(v, Relaxed);
        }
        made.long(SAMPLES_AT).store(1, Release);
        let (number, seen) = found.sample(0).unwrap();
        assert_eq!((number, seen.head, seen.hands[1], found.sample(1)), (1, None, None, None));
        assert_eq!(seen.hands[0], Some(Pose { at_ns: 77, place: Vec3::new(0.0, 1.5, 0.0), turn: Quat::IDENTITY, speed: None }));
        Shared::unlink(&name);
        assert!(Shared::open(&name).is_err());
    }
}
