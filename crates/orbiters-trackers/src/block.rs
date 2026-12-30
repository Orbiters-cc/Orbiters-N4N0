//! The engine's tracker block (`common/vr_trackers.h`, version 1, of obelisk-cli 0.1.23): N4N0 writes it into the overlay's shared
//! memory, and the game gets each tracker in it as an OpenVR device. In the same memory the engine leaves the headset's poses as they
//! came, which SlimeVR needs ([`Received`]).

use crate::{Part, Pose, Quat, Source, Speed, State, Tracker, Vec3};
use std::sync::atomic::{fence, AtomicU32, AtomicU64, Ordering::*};

const MAGIC: u32 = 0x4b54_5256; // "VRTK"
const VERSION: u32 = 1;
pub const SLOTS: usize = 16;
/// Where the block and the headset's poses lie in the overlay's memory, and how much of it they need.
pub const AT: usize = 52224;
pub const RECEIVED_AT: usize = 56320;
pub const NEEDED: usize = RECEIVED_AT + 64 + LOOKS * LOOK;
const HEAD: usize = 64;
pub const SLOT: usize = 224;
const LOOKS: usize = 32;
const LOOK: usize = 200;

const THERE: u32 = 1;
const POSE: u32 = 2;
const SPEED: u32 = 4;
const BATTERY: u32 = 8;
const CHARGING: u32 = 16;

/// The number of the engine's `VRT_` part, which becomes SteamVR's role.
fn role(part: Option<Part>) -> u32 {
    use Part::*;
    match part {
        Some(Hip | LowerWaist | UpperWaist) => 1,
        Some(UpperChest | LowerChest) => 2,
        Some(LeftFoot) => 3,
        Some(RightFoot) => 4,
        Some(LeftKnee | LeftUpperLeg | LeftLowerLeg) => 5,
        Some(RightKnee | RightUpperLeg | RightLowerLeg) => 6,
        Some(LeftElbow | LeftUpperArm | LeftLowerArm) => 7,
        Some(RightElbow | RightUpperArm | RightLowerArm) => 8,
        Some(LeftShoulder) => 9,
        Some(RightShoulder) => 10,
        Some(LeftWrist) => 11,
        Some(RightWrist) => 12,
        Some(LeftAnkle) => 13,
        Some(RightAnkle) => 14,
        Some(Head | Neck | LeftHand | RightHand) | None => 0,
    }
}

/// What the engine takes as a serial.
fn serial_fits(serial: &str) -> bool {
    (1..64).contains(&serial.len()) && serial.bytes().all(|b| (0x20..0x7f).contains(&b))
}

/// A tracker as one `vrt_tracker`, its count left 0. None: the engine would refuse its serial.
pub fn slot(t: &Tracker) -> Option<[u8; SLOT]> {
    if !serial_fits(&t.serial) {
        return None;
    }
    let mut b = [0; SLOT];
    let mut put = |at: usize, bytes: &[u8]| b[at..at + bytes.len()].copy_from_slice(bytes);
    put(8, t.serial.as_bytes());
    // OpenComposite makes a tracker of what has this word in its name. The person's own name for it may be in any script, which the
    // engine does not take.
    put(72, if t.source == Source::Slime { b"SlimeVR Tracker" } else { b"Vive Tracker" });
    put(136, &role(t.part).to_le_bytes());
    let mut flags = 0;
    if t.state != State::Off {
        flags |= THERE;
        if let Some(pose) = t.pose.filter(|p| p.sound() && p.at_ns > 0) {
            flags |= POSE;
            put(152, &pose.at_ns.to_le_bytes());
            let q = pose.turn.normalize();
            for (i, v) in [q.x, q.y, q.z, q.w, pose.place.x, pose.place.y, pose.place.z].into_iter().enumerate() {
                put(160 + 4 * i, &v.to_le_bytes());
            }
            if let Some(s) = pose.speed.filter(|s| s.linear.length() < 50.0 && s.angular.length() < 100.0) {
                flags |= SPEED;
                for (i, v) in s.linear.to_array().into_iter().chain(s.angular.to_array()).enumerate() {
                    put(192 + 4 * i, &v.to_le_bytes());
                }
            }
        }
        if let Some(battery) = t.battery.filter(|b| (0.0..=1.0).contains(&b.share)) {
            flags |= BATTERY | if battery.charging { CHARGING } else { 0 };
            put(144, &battery.share.to_le_bytes());
        }
    }
    put(140, &flags.to_le_bytes());
    Some(b)
}

/// The overlay's shared memory. Every word in it is read and written whole, as the engine on the other side does.
#[derive(Clone, Copy)]
struct Memory(*mut u8);
// SAFETY: whoever made it promised that the memory outlives it ([`Block::over`], [`Received::over`]); all access is atomic.
unsafe impl Send for Memory {}
// SAFETY: as above.
unsafe impl Sync for Memory {}

impl Memory {
    fn long(&self, at: usize) -> &AtomicU64 {
        debug_assert!(at % 8 == 0 && at < NEEDED);
        // SAFETY: inside the memory promised, aligned, and never touched other than atomically on this side.
        unsafe { &*self.0.add(at).cast() }
    }
    fn word(&self, at: usize) -> &AtomicU32 {
        debug_assert!(at % 4 == 0 && at < NEEDED);
        // SAFETY: as above.
        unsafe { &*self.0.add(at).cast() }
    }
}

/// N4N0's side of the block, for one session of the engine.
pub struct Block {
    memory: Memory,
    /// Each serial keeps its slot to the end: the engine takes sixteen in a session, whether they are still there or not.
    slots: Vec<(String, [u8; SLOT])>,
}

impl Block {
    /// Makes the block in the overlay's memory, which is new and all zeros. **Before the overlay's own `magic` is written**: the engine
    /// looks for it once, when it starts.
    ///
    /// # Safety
    /// `memory` is aligned to 8 and has [`NEEDED`] bytes that stay mapped while this lives; nobody else in this process writes there.
    pub unsafe fn over(memory: *mut u8) -> Self {
        let memory = Memory(memory);
        memory.word(AT + 4).store(VERSION, Relaxed);
        memory.word(AT).store(MAGIC, Release);
        Self { memory, slots: Vec::new() }
    }

    /// The block somebody made there before, with the slots as they are: a game goes on while N4N0 starts again. None: there is none.
    ///
    /// # Safety
    /// As [`Block::over`].
    pub unsafe fn again(memory: *mut u8) -> Option<Self> {
        let memory = Memory(memory);
        if memory.word(AT).load(Acquire) != MAGIC || memory.word(AT + 4).load(Relaxed) != VERSION {
            return None;
        }
        let mut slots = Vec::new();
        for i in 0..SLOTS {
            let at = AT + HEAD + i * SLOT;
            let mut bytes = [0; SLOT];
            for (n, word) in bytes.chunks_exact_mut(8).enumerate().skip(1) {
                word.copy_from_slice(&memory.long(at + 8 * n).load(Relaxed).to_le_bytes());
            }
            let serial: Vec<u8> = bytes[8..72].iter().copied().take_while(|b| *b != 0).collect();
            // (Filled from the first on, and never emptied. One that was cut off while it was written is written anew.)
            let Some(serial) = String::from_utf8(serial).ok().filter(|s| serial_fits(s)) else { break };
            let count = memory.long(at);
            count.store(count.load(Relaxed) & !1, Relaxed);
            // (Its count is no part of ours: this one is another than all that comes, so the next is written whatever is there.)
            bytes[0] = 1;
            slots.push((serial, bytes));
        }
        Some(Self { memory, slots })
    }

    /// Whether the engine took it: false until it has started, and for good with one that knows no trackers.
    pub fn taken(&self) -> bool {
        self.memory.word(AT + 8).load(Acquire) != 0
    }

    /// The serials the engine will not have, by its own look at them.
    pub fn refused(&self) -> impl Iterator<Item = &str> {
        let refused = self.memory.word(AT + 12).load(Acquire);
        self.slots.iter().enumerate().filter(move |(i, _)| refused & (1 << i) != 0).map(|(_, (serial, _))| serial.as_str())
    }

    /// Everything the game has from now on: one that is not named any more is gone for it. How many found no room.
    pub fn write(&mut self, trackers: &[&Tracker]) -> usize {
        let mut left_out = 0;
        let mut here = [false; SLOTS];
        for t in trackers {
            let known = self.slots.iter().position(|(serial, _)| *serial == t.serial);
            let (Some(bytes), true) = (slot(t), known.is_some() || self.slots.len() < SLOTS) else {
                left_out += 1;
                continue;
            };
            let i = known.unwrap_or_else(|| {
                self.slots.push((t.serial.clone(), [0; SLOT]));
                self.slots.len() - 1
            });
            here[i] = true;
            self.put(i, bytes);
        }
        for i in 0..self.slots.len() {
            if !here[i] {
                let mut bytes = self.slots[i].1;
                bytes[140..144].fill(0);
                self.put(i, bytes);
            }
        }
        left_out
    }

    fn put(&mut self, i: usize, bytes: [u8; SLOT]) {
        if self.slots[i].1 == bytes {
            return;
        }
        self.slots[i].1 = bytes;
        let at = AT + HEAD + i * SLOT;
        let count = self.memory.long(at);
        let was = count.load(Relaxed);
        count.store(was + 1, Relaxed);
        fence(Release);
        for (n, word) in bytes.chunks_exact(8).enumerate().skip(1) {
            self.memory.long(at + 8 * n).store(u64::from_le_bytes(word.try_into().unwrap_or_default()), Relaxed);
        }
        count.store(was + 2, Release);
    }
}

/// One word of the headset's, untouched by any forecast of ours.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    /// Which one it is, from 1.
    pub number: u64,
    /// The headset's own time of it. The poses' `at_ns` is the same moment on this computer's clock.
    pub headset_ns: i64,
    pub head: Option<Pose>,
    /// Left, right: the grips.
    pub hands: [Option<Pose>; 2],
}

/// The headset's poses as the engine received them.
pub struct Received(Memory);

impl Received {
    /// # Safety
    /// As [`Block::over`].
    pub unsafe fn over(memory: *mut u8) -> Self {
        Self(Memory(memory))
    }

    /// The newest one, if there is one after number `seen`.
    pub fn newest(&self, seen: u64) -> Option<Look> {
        loop {
            let number = self.0.long(RECEIVED_AT).load(Acquire);
            if number == 0 || number == seen {
                return None;
            }
            let at = RECEIVED_AT + 64 + (number as usize % LOOKS) * LOOK;
            let mut bytes = [0; LOOK];
            for (n, word) in bytes.chunks_exact_mut(8).enumerate() {
                word.copy_from_slice(&self.0.long(at + 8 * n).load(Relaxed).to_le_bytes());
            }
            fence(Acquire);
            // The engine writes the next word before it counts it: with 31 more this one may be under its pen.
            if self.0.long(RECEIVED_AT).load(Relaxed).wrapping_sub(number) < LOOKS as u64 - 1 {
                return Some(look(number, &bytes));
            }
        }
    }
}

fn look(number: u64, b: &[u8; LOOK]) -> Look {
    let long = |at: usize| i64::from_le_bytes(std::array::from_fn(|i| b[at + i]));
    let float = |at: usize| f32::from_le_bytes(std::array::from_fn(|i| b[at + i]));
    let three = |at: usize| Vec3::new(float(at), float(at + 4), float(at + 8));
    let (at_ns, valid) = (long(8), long(24) as u32);
    let pose = |who: usize| {
        let at = 32 + 32 * who;
        let pose = Pose {
            at_ns,
            place: three(at + 16),
            turn: Quat::from_xyzw(float(at), float(at + 4), float(at + 8), float(at + 12)),
            speed: (valid >> (4 + 2 * who) & 3 == 3).then(|| Speed { linear: three(128 + 12 * who), angular: three(164 + 12 * who) }),
        };
        (valid & 1 << who != 0 && pose.sound()).then_some(pose)
    };
    Look { number, headset_ns: long(0), head: pose(0), hands: [pose(1), pose(2)] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn tracker(serial: String, n: f32) -> Tracker {
        let pose = Pose {
            at_ns: n as i64 + 1,
            place: Vec3::splat(n / 1e6),
            turn: Quat::IDENTITY,
            speed: Some(Speed { linear: Vec3::splat(n / 1e6), angular: Vec3::splat(n / 1e6) }),
        };
        Tracker { serial, name: None, source: Source::Slime, part: Some(Part::Hip), state: State::Good, battery: None, pose: Some(pose) }
    }

    /// The engine's side, as vrhost reads: a slot is whole or not there. And a serial has one slot for the session.
    #[test]
    fn a_reader_gets_whole_slots_and_a_serial_keeps_its_own() {
        let mut memory = vec![0u64; NEEDED / 8];
        let at = memory.as_mut_ptr().cast::<u8>();
        let mut block = unsafe { Block::over(at) };
        let (other, stop) = (Memory(at), AtomicBool::new(false));
        let read = |slot: usize| {
            let at = AT + HEAD + slot * SLOT;
            let count = other.long(at).load(Acquire);
            let words: Vec<u64> = (1..SLOT / 8).map(|n| other.long(at + 8 * n).load(Relaxed)).collect();
            fence(Acquire);
            (count & 1 == 0 && count == other.long(at).load(Relaxed)).then_some((count, words))
        };
        std::thread::scope(|s| {
            let reader = s.spawn(|| {
                let mut seen = 0;
                while !stop.load(Relaxed) {
                    let Some((count, words)) = read(0).filter(|r| r.0 != 0) else { continue };
                    let time = words[18] as f32 - 1.0;
                    let places: Vec<f32> = [21, 22, 23, 24, 25].iter().flat_map(|w| [words[*w] as u32, (words[*w] >> 32) as u32]).map(f32::from_bits).collect();
                    assert!([0, 1, 2, 4, 5, 6, 7, 8, 9].iter().all(|i| places[*i] == time / 1e6), "torn at count {count}: {time} {places:?}");
                    seen += 1;
                }
                seen
            });
            for n in 0..200_000 {
                block.write(&[&tracker("a".into(), n as f32)]);
            }
            stop.store(true, Relaxed);
            assert!(reader.join().unwrap() > 0);
        });
        let many: Vec<Tracker> = (0..SLOTS).map(|n| tracker(format!("b{n}"), 1.0)).collect();
        assert_eq!(block.write(&many.iter().collect::<Vec<_>>()), 1, "the engine takes sixteen serials in a session, and has had `a`");
        assert_eq!(read(0).unwrap().1[16] >> 32, 0, "`a` is gone for the game");
        block.write(&[&tracker("b3".into(), 2.0), &tracker("a".into(), 7.0)]);
        assert_eq!(read(0).unwrap().1[18], 8, "`a` is back in its slot");
        assert_eq!((read(4).unwrap().1[18], read(1).unwrap().1[16] >> 32), (3, 0));
    }
}
