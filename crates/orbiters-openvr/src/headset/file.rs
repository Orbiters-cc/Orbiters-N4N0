//! The memory N4N0's overlay and obelisk-cli's `vrhost` share: a list of quads and their pictures one way; the headset, the hands and the times the other.
//! Its layout and rules are the fork's (`common/vr_overlay.h`; `docs/mac-vr-overlay.md`, section 3). Neither side waits for the other.

use crate::Matrix34;
use memmap2::MmapRaw;
use std::io;
use std::sync::atomic::{fence, AtomicI64, AtomicU32, AtomicU64, Ordering};

pub const MAGIC: u32 = 0x4c50_5256;
pub const VERSION: u32 = 2;
/// The pictures' pool begins here.
pub const HEADER: usize = 65536;
pub const QUADS: usize = 96;
pub const BUFFERS: usize = 3;
pub const EVENTS: u64 = 64;
pub const SAMPLES: u64 = 128;
pub const FRAMES: u64 = 32;
/// Mostly empty: only what was written to takes memory.
pub const SIZE: u64 = 256 << 20;

/// `Quad::flags`.
pub const SHOWN: u32 = 1;
pub const SIDE_BY_SIDE: u32 = 2;
pub const POINTER: u32 = 8;
/// `Quad::anchor`.
pub const ROOM: u32 = 0;
pub const HEAD: u32 = 1;
pub const LEFT: u32 = 2;
pub const RIGHT: u32 = 3;
pub const FRONT: u32 = 4;
/// Controls: bits of `held`, `touched` and `take`, and `Event::button`.
pub const TRIGGER: u32 = 0;
pub const GRIP: u32 = 1;
pub const PRIMARY: u32 = 2;
pub const SECONDARY: u32 = 3;
pub const STICK: u32 = 4;
pub const MENU: u32 = 5;
pub const STICK_MOVE: u32 = 6;
/// The controls that are pressed and let go.
pub const PRESSED: usize = 6;
/// Every control of a hand.
pub const ALL: u32 = 0x7f;
/// `Event::kind`.
pub const ENTER: u32 = 1;
pub const LEAVE: u32 = 2;
pub const DOWN: u32 = 3;
pub const UP: u32 = 4;
/// What `vrhost` says of the headset.
pub const CONNECTED: u32 = 1;
pub const WORN: u32 = 2;
pub const GAME: u32 = 4;
/// `Hand::on` and `Event::quad`: none.
pub const NO_QUAD: u32 = u32::MAX;

/// A `vrhost` without a sign of life for this long reads nothing any more.
const DEAD_NS: u64 = 1_000_000_000;
/// The pool's grain: a page of an Apple computer's memory, so that either side may wrap a picture for the graphics card.
const PAGE: u64 = 16384;
const ROW: u32 = 256;
const LONGEST: u32 = 4096;

/// Nanoseconds of `CLOCK_UPTIME_RAW`, the one clock of the file.
pub fn now_ns() -> u64 {
    unsafe extern "C" {
        fn clock_gettime_nsec_np(clock: i32) -> u64;
    }
    // SAFETY: a call of the system library without memory of ours; 8 is CLOCK_UPTIME_RAW.
    unsafe { clock_gettime_nsec_np(8) }
}

/// A turn (x, y, z, w) and a place.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub q: [f32; 4],
    pub p: [f32; 3],
    pub pad: f32,
}

impl Default for Place {
    fn default() -> Self {
        Self { q: [0.0, 0.0, 0.0, 1.0], p: [0.0; 3], pad: 0.0 }
    }
}

impl Place {
    pub fn matrix(&self) -> Matrix34 {
        let [x, y, z, w] = self.q;
        let [px, py, pz] = self.p;
        Matrix34 {
            m: [
                [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w), px],
                [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w), py],
                [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y), pz],
            ],
        }
    }

    /// Of a turn and a place, and how much `m` stretches along x and y, which is taken out of it.
    pub fn of(m: &Matrix34) -> (Self, [f32; 2]) {
        let column = |c: usize| [m.m[0][c], m.m[1][c], m.m[2][c]];
        let length = |v: [f32; 3]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
        let stretch = [length(column(0)), length(column(1)), length(column(2))];
        let unit = |c: usize| if stretch[c] > 1e-6 { column(c).map(|x| x / stretch[c]) } else { std::array::from_fn(|r| if r == c { 1.0 } else { 0.0 }) };
        let (a, b, c) = (unit(0), unit(1), unit(2));
        let q = if a[0] + b[1] + c[2] > 0.0 {
            let s = (a[0] + b[1] + c[2] + 1.0).sqrt() * 2.0;
            [(b[2] - c[1]) / s, (c[0] - a[2]) / s, (a[1] - b[0]) / s, s / 4.0]
        } else if a[0] > b[1] && a[0] > c[2] {
            let s = (1.0 + a[0] - b[1] - c[2]).max(1e-9).sqrt() * 2.0;
            [s / 4.0, (b[0] + a[1]) / s, (c[0] + a[2]) / s, (b[2] - c[1]) / s]
        } else if b[1] > c[2] {
            let s = (1.0 + b[1] - a[0] - c[2]).max(1e-9).sqrt() * 2.0;
            [(b[0] + a[1]) / s, s / 4.0, (c[1] + b[2]) / s, (c[0] - a[2]) / s]
        } else {
            let s = (1.0 + c[2] - a[0] - b[1]).max(1e-9).sqrt() * 2.0;
            [(c[0] + a[2]) / s, (c[1] + b[2]) / s, s / 4.0, (a[1] - b[0]) / s]
        };
        let long = q.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
        (Self { q: q.map(|x| x / long), p: column(3), pad: 0.0 }, [stretch[0], stretch[1]])
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Picture {
    pub offset: u64,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    /// 0 BGRA, 1 RGBA.
    pub format: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    pub flags: u32,
    pub anchor: u32,
    pub pose: Place,
    pub width_m: f32,
    pub height_m: f32,
    pub curvature: f32,
    pub alpha: f32,
    pub tint: [f32; 3],
    pub order: u32,
    pub uv: [f32; 4],
    pub latest: u64,
    pub picture: [Picture; BUFFERS],
}

impl Default for Quad {
    fn default() -> Self {
        Self {
            flags: 0, anchor: ROOM, pose: Place::default(), width_m: 1.0, height_m: 1.0, curvature: 0.0, alpha: 1.0, tint: [1.0; 3], order: 0, uv: [0.0, 0.0, 1.0, 1.0], latest: 0,
            picture: [Picture::default(); BUFFERS],
        }
    }
}

impl Quad {
    /// The buffer it names.
    fn names(&self) -> Option<usize> {
        (self.latest != 0).then_some((self.latest & 0xff) as usize)
    }
}

/// Where the head and the hands were at one moment.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub at_ns: i64,
    /// 1 head, 2 left, 4 right; 16, 32, 64: their speeds.
    pub valid: u32,
    pub pad: u32,
    pub head: Place,
    pub grip: [Place; 2],
    pub aim: [Place; 2],
    pub linear: [[f32; 3]; 3],
    pub angular: [[f32; 3]; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hand {
    pub active: u32,
    pub held: u32,
    pub touched: u32,
    /// The [`POINTER`] quad it points at, and where on it.
    pub on: u32,
    pub trigger: f32,
    pub grip: f32,
    pub stick: [f32; 2],
    pub u: f32,
    pub v: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Event {
    pub at_ns: i64,
    pub kind: u32,
    pub hand: u32,
    pub button: u32,
    pub quad: u32,
    pub u: f32,
    pub v: f32,
}

/// A picture of the game that was shown.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub number: u64,
    pub sampled_ns: i64,
    pub shown_ns: i64,
    pub cpu_ms: f32,
    pub gpu_ms: f32,
}

#[repr(C)]
pub(super) struct Shared {
    magic: AtomicU32,
    version: u32,
    size: u64,
    drawer_ns: AtomicU64,
    pub(super) take: [AtomicU32; 2],
    dim: AtomicU32,
    pub(super) recenter: AtomicU32,
    haptic_seq: AtomicU64,
    haptic_hand: u32,
    haptic_strength: f32,
    haptic_seconds: f32,
    pad: u32,
    pub(super) quads_seq: AtomicU64,
    pub(super) quad: [Quad; QUADS],
    pub(super) seen_seq: AtomicU64,
    pub(super) reading: [AtomicU32; QUADS],
    /// 0, or why a shown quad is left out: 1 its numbers, 2 its picture's place or size.
    pub(super) refused: [AtomicU32; QUADS],
    pub(super) beat_ns: AtomicU64,
    pub(super) headset: AtomicU32,
    pad2: u32,
    pub(super) eye_px: [u32; 2],
    pub(super) eye: [Place; 2],
    pub(super) fov: [[f32; 4]; 2],
    pub(super) step_ns: AtomicI64,
    pub(super) period_ns: AtomicI64,
    pub(super) grid_ns: AtomicI64,
    pub(super) photon_ns: AtomicI64,
    pub(super) samples: AtomicU64,
    pub(super) sample: [Sample; SAMPLES as usize],
    pub(super) hands_seq: AtomicU64,
    pub(super) hand: [Hand; 2],
    pub(super) events: AtomicU64,
    pub(super) event: [Event; EVENTS as usize],
    pub(super) frames: AtomicU64,
    pub(super) frame: [Frame; FRAMES as usize],
}

// (As the C compiler lays `vrp_shared` out.)
const _: () = {
    assert!(size_of::<Quad>() == 168 && size_of::<Sample>() == 248 && size_of::<Hand>() == 40 && size_of::<Event>() == 32 && size_of::<Frame>() == 32);
    assert!(std::mem::offset_of!(Shared, quads_seq) == 64 && std::mem::offset_of!(Shared, quad) == 72);
    assert!(size_of::<Shared>() == 52056 && size_of::<Shared>() <= HEADER);
};

fn wrong() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

/// The memory called `name` (a slash and at most 30 letters), made anew or as it is there.
fn shared_memory(name: &str, new: bool) -> io::Result<std::fs::File> {
    use std::os::fd::FromRawFd as _;
    unsafe extern "C" {
        // (With its variadic last argument, which Apple's processors take from another place than a named one.)
        fn shm_open(name: *const std::ffi::c_char, flags: i32, ...) -> i32;
    }
    let name = std::ffi::CString::new(name)?;
    // O_RDWR, and with `new` O_CREAT | O_EXCL (sys/fcntl.h).
    let flags = 0x2 | if new { 0x200 | 0x800 } else { 0 };
    // SAFETY: a NUL-terminated name; the mode as the C int a variadic argument is.
    let fd = unsafe { shm_open(name.as_ptr(), flags, 0o600i32) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: just opened, and nobody else's.
    Ok(unsafe { std::fs::File::from_raw_fd(fd) })
}

/// Takes the name away: who has the memory keeps it, nobody else finds it any more.
pub fn unlink(name: &str) {
    unsafe extern "C" {
        fn shm_unlink(name: *const std::ffi::c_char) -> i32;
    }
    if let Ok(name) = std::ffi::CString::new(name) {
        // SAFETY: a NUL-terminated name.
        unsafe { shm_unlink(name.as_ptr()) };
    }
}

/// The memory, mapped.
pub(super) struct Map(MmapRaw);

impl Map {
    pub(super) fn open(name: &str) -> io::Result<Self> {
        let map = Self(MmapRaw::map_raw(&shared_memory(name, false)?)?);
        if map.0.len() <= HEADER {
            return Err(wrong());
        }
        let shared = map.shared();
        if shared.magic.load(Ordering::Acquire) != MAGIC || shared.version != VERSION || shared.size != map.0.len() as u64 {
            return Err(wrong());
        }
        Ok(map)
    }

    pub(super) fn shared(&self) -> &Shared {
        // SAFETY: mapped for as long as `self`, page aligned and longer than the header (`open`); what is written while it is read is atomic or goes through `at`.
        unsafe { &*self.at() }
    }

    pub(super) fn at(&self) -> *mut Shared {
        self.0.as_mut_ptr().cast()
    }

    /// `len` bytes from `offset`, when they are all in the pool.
    pub(super) fn bytes(&self, offset: u64, len: u64) -> Option<*mut u8> {
        let end = offset.checked_add(len)?;
        // SAFETY: inside the mapping, by the line before.
        (offset >= HEADER as u64 && end <= self.0.len() as u64).then(|| unsafe { self.0.as_mut_ptr().add(offset as usize) })
    }

    /// Number `n` of a ring of `N` whose newest number is `count`; none once its place is being written again.
    fn of_ring<T: Copy>(&self, count: &AtomicU64, ring: *const T, len: u64, n: u64) -> Option<T> {
        // SAFETY: inside the ring; numbers alone, whatever their bits, and thrown away when they were written meanwhile.
        let read = unsafe { ring.add((n % len) as usize).read_volatile() };
        fence(Ordering::Acquire);
        (count.load(Ordering::Relaxed) - n < len - 1).then_some(read)
    }
}

/// Makes the memory anew, which only this user can open: an empty list. What was there by that name is forgotten.
pub fn make(name: &str) -> io::Result<()> {
    unlink(name);
    let made = shared_memory(name, true)?;
    made.set_len(SIZE)?;
    let map = MmapRaw::map_raw(&made)?;
    // SAFETY: the mapping is longer than the header, page aligned, and nobody takes it before `magic` is there; the fields not written are zero, as new memory is.
    unsafe {
        let shared = map.as_mut_ptr().cast::<Shared>();
        (*shared).version = VERSION;
        (*shared).size = SIZE;
        (*shared).magic.store(MAGIC, Ordering::Release);
    }
    Ok(())
}

/// Whether memory of this layout is there by that name.
pub fn is_there(name: &str) -> bool {
    Map::open(name).is_ok()
}

/// The pool's free parts, in order: where each begins and how long it is.
#[derive(Debug)]
pub(super) struct Pool(pub(super) Vec<(u64, u64)>);

impl Pool {
    pub(super) fn take(&mut self, size: u64) -> Option<(u64, u64)> {
        let i = self.0.iter().position(|part| part.1 >= size)?;
        let (at, len) = self.0[i];
        if len == size {
            self.0.remove(i);
        } else {
            self.0[i] = (at + size, len - size);
        }
        Some((at, size))
    }

    pub(super) fn give(&mut self, (at, len): (u64, u64)) {
        let i = self.0.partition_point(|part| part.0 < at);
        self.0.insert(i, (at, len));
        for i in [i, i.wrapping_sub(1)] {
            if let (Some(&a), Some(&b)) = (self.0.get(i), self.0.get(i.wrapping_add(1))) {
                if a.0 + a.1 == b.0 {
                    self.0[i].1 += b.1;
                    self.0.remove(i + 1);
                }
            }
        }
    }
}

/// One of a quad's buffers.
#[derive(Clone, Copy, Debug, Default)]
struct Buffer {
    place: Option<(u64, u64)>,
    /// The first list that does not name it.
    until: u64,
}

#[derive(Debug, Default)]
struct Slot {
    /// As it stands in the file.
    quad: Quad,
    used: bool,
    count: u64,
    buffers: [Buffer; BUFFERS],
}

/// The overlay's end.
pub struct Drawer {
    map: Map,
    slots: Vec<Slot>,
    pool: Pool,
    seq: u64,
    /// The list as this drawer found it is no longer read: `vrhost` has seen the empty one (its number) and holds nothing.
    settled: bool,
    empty: u64,
    heard: u64,
}

impl Drawer {
    /// Goes on in the memory called `name` with an empty list: what another drawer left there is taken away.
    pub fn open(name: &str) -> io::Result<Self> {
        let map = Map::open(name)?;
        let length = map.shared().size - HEADER as u64;
        let slots = (0..QUADS)
            // SAFETY: inside the mapping; a number.
            .map(|q| Slot { count: unsafe { (&raw const (*map.at()).quad[q].latest).read_volatile() } >> 8, ..Default::default() })
            .collect();
        let mut drawer = Self { map, slots, pool: Pool(vec![(HEADER as u64, length)]), seq: 0, settled: false, empty: 0, heard: 0 };
        let shared = drawer.map.shared();
        // (Even, whatever a drawer that died in the middle of a write left.)
        drawer.seq = shared.quads_seq.load(Ordering::Acquire).next_multiple_of(2);
        drawer.heard = shared.events.load(Ordering::Acquire);
        drawer.take([0; 2]);
        drawer.clear();
        drawer.beat();
        Ok(drawer)
    }

    fn write(&mut self, quads: std::ops::Range<usize>) {
        let shared = self.map.shared();
        shared.quads_seq.store(self.seq + 1, Ordering::Relaxed);
        fence(Ordering::Release);
        for q in quads {
            // SAFETY: the drawer's own part of the file, inside the mapping.
            unsafe { (&raw mut (*self.map.at()).quad[q]).write_volatile(self.slots[q].quad) };
        }
        self.seq += 2;
        shared.quads_seq.store(self.seq, Ordering::Release);
    }

    fn clear(&mut self) {
        for slot in &mut self.slots {
            slot.quad = Quad::default();
        }
        self.write(0..QUADS);
        self.empty = self.seq;
    }

    /// The drawer lives: without this its quads go and the game gets its controls back.
    pub fn beat(&self) {
        self.map.shared().drawer_ns.store(now_ns(), Ordering::Release);
    }

    /// `vrhost` has shown a sign of life within the last `within` nanoseconds.
    pub fn host_lives(&self, within: u64) -> bool {
        let beat = self.map.shared().beat_ns.load(Ordering::Acquire);
        beat != 0 && now_ns().saturating_sub(beat) < within
    }

    /// Whether `vrhost` can no longer read buffer `b` of quad `q`. The list it draws by is looked at before what it still reads: it says the one after the other.
    fn unread(&self, q: usize, b: usize) -> bool {
        let slot = &self.slots[q];
        if slot.quad.names() == Some(b) {
            return false;
        }
        let shared = self.map.shared();
        !self.host_lives(DEAD_NS) || (self.settled && shared.seen_seq.load(Ordering::Acquire) >= slot.buffers[b].until && shared.reading[q].load(Ordering::Acquire) & (1 << b) == 0)
    }

    /// A quad for an overlay; none left: every one is taken.
    pub fn claim(&mut self) -> Option<usize> {
        let q = self.slots.iter().position(|slot| !slot.used)?;
        self.slots[q].used = true;
        Some(q)
    }

    pub fn release(&mut self, q: usize) {
        self.set(q, |quad| *quad = Quad::default());
        self.slots[q].used = false;
    }

    pub fn quad(&self, q: usize) -> &Quad {
        &self.slots[q].quad
    }

    /// Changes a quad; the list goes out anew only when it is another one then.
    pub fn set(&mut self, q: usize, change: impl FnOnce(&mut Quad)) {
        let was = self.slots[q].quad;
        change(&mut self.slots[q].quad);
        if self.slots[q].quad == was {
            return;
        }
        self.write(q..q + 1);
        if let Some(b) = was.names().filter(|_| was.latest != self.slots[q].quad.latest) {
            self.slots[q].buffers[b].until = self.seq;
        }
    }

    /// Shows `rgba` (whole, top row first, premultiplied or not) on quad `q`. False while each of its other buffers is being read or the pool has no room: to be asked again.
    pub fn put(&mut self, q: usize, rgba: &[u8], [width, height]: [u32; 2], premultiplied: bool) -> bool {
        if width == 0 || height == 0 || width > LONGEST || height > LONGEST || rgba.len() != width as usize * height as usize * 4 {
            return true;
        }
        if !self.settled {
            let shared = self.map.shared();
            self.settled = !self.host_lives(DEAD_NS) || (shared.seen_seq.load(Ordering::Acquire) >= self.empty && shared.reading.iter().all(|r| r.load(Ordering::Acquire) == 0));
        }
        let stride = (width * 4).next_multiple_of(ROW);
        let need = (u64::from(stride) * u64::from(height)).next_multiple_of(PAGE);
        let fits = |place: Option<(u64, u64)>| place.is_some_and(|(_, len)| len >= need && len <= need * 4);
        let free = || (0..BUFFERS).filter(|&b| self.unread(q, b));
        let Some(b) = free().find(|&b| fits(self.slots[q].buffers[b].place)).or_else(|| free().next()) else { return false };
        if !fits(self.slots[q].buffers[b].place) {
            if let Some(place) = self.slots[q].buffers[b].place.take() {
                self.pool.give(place);
            }
            let place = self.pool.take(need).or_else(|| {
                self.sweep();
                self.pool.take(need)
            });
            self.slots[q].buffers[b].place = place;
        }
        let Some((offset, _)) = self.slots[q].buffers[b].place else { return false };
        let row = width as usize * 4;
        for (y, from) in rgba.chunks_exact(row).enumerate() {
            let Some(to) = self.map.bytes(offset + y as u64 * u64::from(stride), row as u64) else { return false };
            // SAFETY: inside the pool (`bytes`), in a place that is this buffer's alone and that nobody reads (`unread`).
            let to = unsafe { std::slice::from_raw_parts_mut(to, row) };
            to.copy_from_slice(from);
            if !premultiplied {
                for px in to.as_chunks_mut::<4>().0.iter_mut().filter(|px| px[3] != 255) {
                    let a = u32::from(px[3]);
                    for c in &mut px[..3] {
                        *c = ((u32::from(*c) * a + 127) / 255) as u8;
                    }
                }
            }
        }
        self.slots[q].count += 1;
        let latest = (self.slots[q].count << 8) | b as u64;
        self.set(q, |quad| {
            quad.picture[b] = Picture { offset, width, height, stride, format: 1 };
            quad.latest = latest;
        });
        true
    }

    /// Gives back every place nobody reads and no quad shows.
    fn sweep(&mut self) {
        for q in 0..QUADS {
            for b in 0..BUFFERS {
                if self.slots[q].buffers[b].place.is_some() && self.unread(q, b) {
                    self.pool.give(self.slots[q].buffers[b].place.take().expect("just seen"));
                }
            }
        }
    }

    /// The controls of each hand the game does not get.
    pub fn take(&self, controls: [u32; 2]) {
        for (hand, bits) in controls.into_iter().enumerate() {
            self.map.shared().take[hand].store(bits, Ordering::Release);
        }
    }

    /// Puts what stands before the wearer there again.
    pub fn recenter(&self) {
        self.map.shared().recenter.fetch_add(1, Ordering::Release);
    }

    pub fn headset(&self) -> u32 {
        if self.host_lives(DEAD_NS) { self.map.shared().headset.load(Ordering::Acquire) } else { 0 }
    }

    /// Each eye's picture size, its place in the head's space and its sides (left, right, up, down, radians).
    pub fn eyes(&self) -> ([u32; 2], [Place; 2], [[f32; 4]; 2]) {
        let at = self.map.at();
        // SAFETY: inside the mapping; numbers that stand still once `vrhost` told them.
        unsafe { ((&raw const (*at).eye_px).read_volatile(), (&raw const (*at).eye).read_volatile(), (&raw const (*at).fov).read_volatile()) }
    }

    /// One of the headset's frames, a deadline of its grid, and from a frame's start to its light.
    pub fn grid(&self) -> (i64, i64, i64) {
        let shared = self.map.shared();
        let step = shared.step_ns.load(Ordering::Relaxed);
        let step = if (1_000_000..=100_000_000).contains(&step) { step } else { 1_000_000_000 / 72 };
        (step, shared.grid_ns.load(Ordering::Relaxed), shared.photon_ns.load(Ordering::Relaxed).clamp(0, 200_000_000))
    }

    /// The newest sample whose time is not after `at_ns` and that is one of the last `most`, with the one that followed it.
    pub fn sample_before(&self, at_ns: i64, most: u64) -> Option<(Sample, Option<Sample>)> {
        let count = &self.map.shared().samples;
        let newest = count.load(Ordering::Acquire);
        let ring = (&raw const self.map.shared().sample).cast::<Sample>();
        let mut after = None;
        for n in (newest.saturating_sub(most.min(SAMPLES - 2)) + 1..=newest).rev() {
            let Some(sample) = self.map.of_ring(count, ring, SAMPLES, n) else { break };
            if sample.at_ns <= at_ns {
                return Some((sample, after));
            }
            after = Some(sample);
        }
        // (Older than all there is: as it was at the oldest.)
        after.map(|sample| (sample, None))
    }

    /// The first quad `vrhost` leaves out, and why.
    pub fn refused(&self) -> Option<(usize, u32)> {
        self.map.shared().refused.iter().map(|r| r.load(Ordering::Relaxed)).enumerate().find(|r| r.1 != 0)
    }

    /// Both hands as they are now; none while they are being written.
    pub fn hands(&self) -> Option<[Hand; 2]> {
        let shared = self.map.shared();
        for _ in 0..8 {
            let before = shared.hands_seq.load(Ordering::Acquire);
            if before % 2 == 0 {
                // SAFETY: numbers alone; one written meanwhile is thrown away by the count.
                let hands = unsafe { (&raw const shared.hand).read_volatile() };
                fence(Ordering::Acquire);
                if shared.hands_seq.load(Ordering::Relaxed) == before {
                    return Some(hands);
                }
            }
            std::hint::spin_loop();
        }
        None
    }

    /// What the hands did since the last call, in order; none when some of it was lost.
    pub fn events(&mut self) -> Option<Vec<Event>> {
        let count = &self.map.shared().events;
        let newest = count.load(Ordering::Acquire);
        let from = std::mem::replace(&mut self.heard, newest);
        if newest < from || newest - from >= EVENTS {
            return None;
        }
        let ring = (&raw const self.map.shared().event).cast::<Event>();
        (from + 1..=newest).map(|n| self.map.of_ring(count, ring, EVENTS, n)).collect()
    }

    /// The last `most` pictures of the game, the oldest first.
    pub fn frames(&self, most: u64) -> Vec<Frame> {
        let count = &self.map.shared().frames;
        let newest = count.load(Ordering::Acquire);
        let ring = (&raw const self.map.shared().frame).cast::<Frame>();
        (newest.saturating_sub(most.min(FRAMES - 2)) + 1..=newest).filter_map(|n| self.map.of_ring(count, ring, FRAMES, n)).collect()
    }
}

impl Drop for Drawer {
    fn drop(&mut self) {
        self.take([0; 2]);
        self.clear();
        self.map.shared().drawer_ns.store(0, Ordering::Release);
    }
}
