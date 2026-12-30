//! The panel in the headset on a Mac: one file mapped by N4N0, which draws the picture, and by obelisk-cli's `vrhost`, which shows it and says what the hands do on it.
//! The layout and its rules are the fork's (`common/vr_panel.h`, `docs/PANEL.md`), version 1. Nothing is sent, and neither waits for the other.

use memmap2::MmapRaw;
use std::io;
use std::path::Path;
use std::sync::atomic::{fence, AtomicU32, AtomicU64, Ordering};

pub const MAGIC: u32 = 0x4c50_5256;
pub const VERSION: u32 = 1;
/// The pictures begin here.
pub const HEADER: usize = 16384;
pub const BUFFERS: usize = 3;
const EVENTS: u64 = 64;

/// What the drawer asks for (`flags`): shown; pointed at by the hands.
pub const SHOWN: u32 = 1;
pub const POINTER: u32 = 2;

/// What `vrhost` says of the headset: the app takes pictures; a game's pictures come.
pub const CONNECTED: u32 = 1;
pub const GAME: u32 = 4;

/// `Event::kind`.
pub const ENTER: u32 = 1;
pub const LEAVE: u32 = 2;
pub const DOWN: u32 = 3;
pub const UP: u32 = 4;
/// `Event::button`.
pub const TRIGGER: u32 = 0;

/// One thing a hand did on the panel; `u` and `v` count from its upper left, 0 to 1.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Event {
    pub at_ns: i64,
    pub kind: u32,
    pub hand: u32,
    pub button: u32,
    pub u: f32,
    pub v: f32,
    pub pad: u32,
}

/// Where a hand points now, and what it holds.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hand {
    pub active: u32,
    pub on: u32,
    pub u: f32,
    pub v: f32,
    pub buttons: u32,
    pub trigger: f32,
    pub grip: f32,
    pub stick_x: f32,
    pub stick_y: f32,
    pub distance: f32,
    pub aim_q: [f32; 4],
    pub aim_p: [f32; 3],
    pub pad: u32,
}

#[repr(C)]
struct Shared {
    magic: AtomicU32,
    version: u32,
    width: u32,
    height: u32,
    stride: u32,
    format: u32,
    buffer_size: u64,
    latest: AtomicU64,
    flags: AtomicU32,
    /// Floats, by their bits.
    width_m: AtomicU32,
    distance_m: AtomicU32,
    below_m: AtomicU32,
    recenter: AtomicU32,
    pub pad: u32,
    haptic_seq: AtomicU64,
    haptic_hand: u32,
    haptic_strength: f32,
    haptic_seconds: f32,
    pad2: u32,
    reading: AtomicU64,
    beat_ns: AtomicU64,
    headset: AtomicU32,
    pad3: u32,
    head_q: [f32; 4],
    head_p: [f32; 3],
    pad4: f32,
    hands_seq: AtomicU64,
    hand: [Hand; 2],
    events: AtomicU64,
    event: [Event; EVENTS as usize],
}

// (As the C compiler lays `vrp_shared` out.)
const _: () = {
    assert!(size_of::<Event>() == 32 && size_of::<Hand>() == 72);
    assert!(std::mem::offset_of!(Shared, buffer_size) == 24 && std::mem::offset_of!(Shared, latest) == 32 && std::mem::offset_of!(Shared, haptic_seq) == 64);
    assert!(std::mem::offset_of!(Shared, reading) == 88 && std::mem::offset_of!(Shared, hands_seq) == 144 && std::mem::offset_of!(Shared, hand) == 152);
    assert!(std::mem::offset_of!(Shared, events) == 296 && std::mem::offset_of!(Shared, event) == 304 && size_of::<Shared>() == 2352 && size_of::<Shared>() <= HEADER);
};

/// The picture's size in pixels, and how wide it is and how far it stands, in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub px: [u32; 2],
    pub width_m: f32,
    pub distance_m: f32,
}

/// Home's: as wide as SteamVR's dashboard looks, near enough that a pixel of the page is about one of the headset's.
pub const HOME: Shape = Shape { px: [1280, 800], width_m: 1.6, distance_m: 1.6 };

/// Makes the panel's file anew at `file`, in a folder of its own that only this user can open: shown and pointed at, with no picture yet.
#[cfg(unix)]
pub fn make(file: &Path, shape: Shape) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _};
    let folder = file.parent().ok_or(io::ErrorKind::InvalidInput)?;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let stride = (shape.px[0] * 4).next_multiple_of(256);
    let buffer = (u64::from(stride) * u64::from(shape.px[1])).next_multiple_of(HEADER as u64);
    let made = std::fs::OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(file)?;
    made.set_len(HEADER as u64 + BUFFERS as u64 * buffer)?;
    let map = MmapRaw::map_raw(&made)?;
    // SAFETY: the mapping is as long as the header at least, page aligned, and this file's name is nobody's yet; the fields not written are zero, as a new file is.
    unsafe {
        let shared = map.as_mut_ptr().cast::<Shared>();
        (*shared).version = VERSION;
        [(*shared).width, (*shared).height] = shape.px;
        (*shared).stride = stride;
        (*shared).buffer_size = buffer;
        (*shared).width_m.store(shape.width_m.to_bits(), Ordering::Relaxed);
        (*shared).distance_m.store(shape.distance_m.to_bits(), Ordering::Relaxed);
        (*shared).flags.store(SHOWN | POINTER, Ordering::Relaxed);
        (*shared).magic.store(MAGIC, Ordering::Release);
    }
    Ok(())
}

type Area = [u32; 4];

fn around(a: Area, b: Area) -> Area {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// The drawer's end of a panel's file.
pub struct Panel {
    map: MmapRaw,
    width: usize,
    height: usize,
    stride: usize,
    buffer_size: usize,
    /// What each buffer lacks of the newest picture.
    lacks: [Option<Area>; BUFFERS],
    /// The newest picture has not been handed over yet.
    waits: bool,
    seen: u64,
}

impl Panel {
    pub fn open(file: &Path) -> io::Result<Self> {
        let map = MmapRaw::map_raw(&std::fs::OpenOptions::new().read(true).write(true).open(file)?)?;
        let wrong = || io::Error::from(io::ErrorKind::InvalidData);
        if map.len() < HEADER {
            return Err(wrong());
        }
        // SAFETY: long enough and page aligned; what is read here is written before `magic` and never again.
        let (width, height, stride, buffer_size) = unsafe {
            let shared = &*map.as_mut_ptr().cast::<Shared>();
            if shared.magic.load(Ordering::Acquire) != MAGIC || shared.version != VERSION || shared.format != 0 {
                return Err(wrong());
            }
            (shared.width as usize, shared.height as usize, shared.stride as usize, usize::try_from(shared.buffer_size).map_err(|_| wrong())?)
        };
        let whole = |len: usize| buffer_size.checked_mul(BUFFERS).and_then(|all| all.checked_add(HEADER)) == Some(len);
        if width == 0 || height == 0 || width.checked_mul(4).is_none_or(|row| row > stride) || stride.checked_mul(height).is_none_or(|all| all > buffer_size) || !whole(map.len()) {
            return Err(wrong());
        }
        let mut panel = Panel { map, width, height, stride, buffer_size, lacks: [Some([0, 0, width as u32, height as u32]); BUFFERS], waits: false, seen: 0 };
        // (What was pressed before this drawer was there is nothing to it.)
        panel.seen = panel.shared().events.load(Ordering::Acquire);
        Ok(panel)
    }

    fn shared(&self) -> &Shared {
        // SAFETY: mapped for as long as `self`; every field both sides write is atomic or read through a pointer (`hands`, `events`, `tick`).
        unsafe { &*self.map.as_mut_ptr().cast::<Shared>() }
    }

    /// `vrhost`'s word on the headset ([`CONNECTED`], [`GAME`]).
    pub fn headset(&self) -> u32 {
        self.shared().headset.load(Ordering::Acquire)
    }

    /// Shows the panel, and lets the hands point at it, or neither. Shown again, it is in front of the wearer.
    pub fn show(&self, on: bool) {
        let shared = self.shared();
        let flags = if on { SHOWN | POINTER } else { 0 };
        if shared.flags.load(Ordering::Relaxed) == flags {
            return;
        }
        if on {
            shared.recenter.fetch_add(1, Ordering::Release);
        }
        shared.flags.store(flags, Ordering::Release);
    }

    /// A short tick in `hand`.
    pub fn tick(&self, hand: usize) {
        let shared = self.map.as_mut_ptr().cast::<Shared>();
        // SAFETY: the drawer's own fields, written before the number that says so.
        unsafe {
            (&raw mut (*shared).haptic_hand).write_volatile(hand as u32);
            (&raw mut (*shared).haptic_strength).write_volatile(0.3);
            (&raw mut (*shared).haptic_seconds).write_volatile(0.01);
        }
        self.shared().haptic_seq.fetch_add(1, Ordering::Release);
    }

    /// A new picture is there, `damage` of it other than the one before ([`Panel::hand_over`] gives it on).
    pub fn changed(&mut self, damage: Area) {
        for lacks in &mut self.lacks {
            *lacks = Some(lacks.map_or(damage, |area| around(area, damage)));
        }
        self.waits = true;
    }

    /// Puts the newest picture (`rgba`, premultiplied, whole) into a buffer nobody reads and says so; `corner` gives how much of a pixel is there. False while every other
    /// buffer is being read: asked again in a moment. True with nothing new, too.
    pub fn hand_over(&mut self, rgba: &[u8], corner: impl Fn(usize, usize) -> f32) -> bool {
        if !self.waits {
            return true;
        }
        assert_eq!(rgba.len(), self.width * self.height * 4, "the panel's own size"); // i18n: not shown (a programming error)
        let latest = self.shared().latest.load(Ordering::Acquire);
        let reading = self.shared().reading.load(Ordering::SeqCst);
        let shown = (latest != 0).then_some((latest & 0xff) as usize);
        let Some(buffer) = (0..BUFFERS).find(|i| Some(*i) != shown && reading & (1 << i) == 0) else { return false };
        if let Some([x0, y0, x1, y1]) = self.lacks[buffer].take() {
            let (x1, y1) = ((x1 as usize).min(self.width), (y1 as usize).min(self.height));
            for y in y0 as usize..y1 {
                let from = &rgba[(y * self.width + x0 as usize) * 4..(y * self.width + x1) * 4];
                // SAFETY: inside this buffer (`open` checked its size), which nobody reads: not the newest, and its bit is not set.
                let to = unsafe { std::slice::from_raw_parts_mut(self.map.as_mut_ptr().add(HEADER + buffer * self.buffer_size + y * self.stride + x0 as usize * 4), from.len()) };
                for (i, (to, from)) in to.as_chunks_mut::<4>().0.iter_mut().zip(from.as_chunks::<4>().0).enumerate() {
                    let there = corner(x0 as usize + i, y);
                    let of = |c: u8| if there >= 1.0 { c } else { (f32::from(c) * there).round() as u8 };
                    *to = [of(from[2]), of(from[1]), of(from[0]), of(from[3])];
                }
            }
        }
        self.shared().latest.store((((latest >> 8) + 1) << 8) | buffer as u64, Ordering::SeqCst);
        self.waits = false;
        true
    }

    /// Both hands as they are now; none while they are being written.
    pub fn hands(&self) -> Option<[Hand; 2]> {
        let shared = self.shared();
        for _ in 0..8 {
            let before = shared.hands_seq.load(Ordering::Acquire);
            if before % 2 == 0 {
                // SAFETY: numbers alone, whatever their bits; one written meanwhile is thrown away by the count.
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

    /// What the hands did since the last call, in order. The second is false when some of it was lost: what was held is to be let go.
    pub fn events(&mut self) -> (Vec<Event>, bool) {
        let shared = self.shared();
        let newest = shared.events.load(Ordering::Acquire);
        let mut out = Vec::new();
        let mut whole = newest >= self.seen && newest - self.seen <= EVENTS;
        if whole {
            for n in self.seen + 1..=newest {
                // SAFETY: as in `hands`; one overwritten meanwhile is seen by the count below.
                out.push(unsafe { (&raw const shared.event[(n % EVENTS) as usize]).read_volatile() });
            }
            fence(Ordering::Acquire);
            // (The next one may be in writing now, in the place of the one 64 before it.)
            whole = out.is_empty() || shared.events.load(Ordering::Relaxed) - self.seen < EVENTS;
        }
        if !whole {
            out.clear();
        }
        self.seen = newest;
        (out, whole)
    }
}

/// The other end, as `vrhost` has it: for tests, and pictures of what the headset gets.
pub mod stand_in {
    use super::*;

    pub struct Host(pub(super) Panel);

    impl Host {
        pub fn open(file: &Path) -> io::Result<Self> {
            Panel::open(file).map(Host)
        }

        fn at(&self) -> *mut Shared {
            self.0.map.as_mut_ptr().cast()
        }

        pub fn headset(&self, flags: u32) {
            self.0.shared().headset.store(flags, Ordering::Release);
        }

        pub fn flags(&self) -> u32 {
            self.0.shared().flags.load(Ordering::Acquire)
        }

        pub fn recentred(&self) -> u32 {
            self.0.shared().recenter.load(Ordering::Acquire)
        }

        pub fn hand(&self, hand: usize, now: Hand) {
            let shared = self.0.shared();
            shared.hands_seq.fetch_add(1, Ordering::AcqRel);
            // SAFETY: the host's own field, inside the mapping.
            unsafe { (&raw mut (*self.at()).hand[hand]).write_volatile(now) };
            shared.hands_seq.fetch_add(1, Ordering::Release);
        }

        pub fn did(&self, kind: u32, hand: u32, button: u32, [u, v]: [f32; 2]) {
            let shared = self.0.shared();
            let n = shared.events.load(Ordering::Relaxed) + 1;
            // SAFETY: as above.
            unsafe { (&raw mut (*self.at()).event[(n % EVENTS) as usize]).write_volatile(Event { at_ns: 0, kind, hand, button, u, v, pad: 0 }) };
            shared.events.store(n, Ordering::Release);
        }

        /// The buffer of the newest picture and its count, marked as read from now on until [`Host::done`].
        pub fn take(&self) -> Option<(u64, usize)> {
            let shared = self.0.shared();
            let latest = shared.latest.load(Ordering::SeqCst);
            (latest != 0).then(|| {
                shared.reading.fetch_or(1 << (latest & 0xff), Ordering::SeqCst);
                (latest >> 8, (latest & 0xff) as usize)
            })
        }

        pub fn done(&self, buffer: usize) {
            self.0.shared().reading.fetch_and(!(1 << buffer), Ordering::SeqCst);
        }

        /// A buffer's picture, BGRA, with no room between its rows.
        pub fn picture(&self, buffer: usize) -> Vec<u8> {
            (0..self.0.height)
                .flat_map(|y| {
                    // SAFETY: inside the mapping (`Panel::open`); a stand-in reads what it holds by `take`.
                    unsafe { std::slice::from_raw_parts(self.0.map.as_mut_ptr().add(HEADER + buffer * self.0.buffer_size + y * self.0.stride), self.0.width * 4) }.to_vec()
                })
                .collect()
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::stand_in::Host;
    use super::*;

    const PX: [u32; 2] = [70, 3];

    fn panel(name: &str) -> (std::path::PathBuf, Panel, Host) {
        let folder = std::env::temp_dir().join(format!("orbiters-headset-panel-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let file = folder.join("panel");
        make(&file, Shape { px: PX, width_m: 1.6, distance_m: 1.6 }).unwrap();
        let (panel, host) = (Panel::open(&file).unwrap(), Host::open(&file).unwrap());
        (folder, panel, host)
    }

    /// A buffer the headset reads is never drawn into, nor is the newest one; one that missed pictures has all of them when its turn comes; red and blue change places.
    #[test]
    fn a_picture_goes_into_a_buffer_nobody_reads_and_is_whole() {
        let (folder, mut panel, host) = panel("buffers");
        let mut rgba: Vec<u8> = [1u8, 2, 3, 255].repeat((PX[0] * PX[1]) as usize);
        let bgra = |rgba: &[u8]| rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect::<Vec<u8>>();
        assert_eq!(host.take(), None);
        panel.changed([0, 0, PX[0], PX[1]]);
        assert!(panel.hand_over(&rgba, |_, _| 1.0));
        let (first, held) = host.take().unwrap();
        assert_eq!(host.picture(held), bgra(&rgba));
        let before = host.picture(held);
        // Each picture changes one pixel, while the first is still being read.
        for x in 1..6u32 {
            rgba[x as usize * 4] = 100 + x as u8;
            panel.changed([x, 0, x + 1, 1]);
            assert!(panel.hand_over(&rgba, |_, _| 1.0));
            let (count, buffer) = host.take().unwrap();
            assert_eq!((count, buffer != held), (first + u64::from(x), true));
            assert_eq!(host.picture(buffer), bgra(&rgba), "picture {x}");
            host.done(buffer);
        }
        assert_eq!(host.picture(held), before, "untouched while it is read");
        // All read: the picture waits, and goes once one is let go.
        let (_, newest) = host.take().unwrap();
        host.0.shared().reading.store(0b111, Ordering::SeqCst);
        rgba[0] = 9;
        panel.changed([0, 0, 1, 1]);
        assert!(!panel.hand_over(&rgba, |_, _| 1.0));
        host.done(held);
        assert!(panel.hand_over(&rgba, |_, _| 1.0));
        assert_eq!(host.take().unwrap().1, held);
        assert_ne!(held, newest);
        assert_eq!(host.picture(held), bgra(&rgba));
        // Another drawer goes on from there.
        let mut again = Panel::open(&folder.join("panel")).unwrap();
        again.changed([0, 0, 1, 1]);
        host.0.shared().reading.store(0, Ordering::SeqCst);
        assert!(again.hand_over(&rgba, |_, _| 1.0));
        assert_eq!(host.take().unwrap().0, first + 7);
        let _ = std::fs::remove_dir_all(folder);
    }

    /// Every press between two looks comes, in order, up to the ring's length; past it nothing false does, and that is said.
    #[test]
    fn presses_between_two_looks_are_all_there_or_said_to_be_lost() {
        let (folder, mut panel, host) = panel("events");
        for n in 0..63 {
            host.did(DOWN, n, TRIGGER, [0.5, 0.5]);
        }
        let (events, whole) = panel.events();
        assert!(whole && events.iter().map(|e| e.hand).eq(0..63), "{events:?}");
        for n in 0..70 {
            host.did(DOWN, n, TRIGGER, [0.5, 0.5]);
        }
        assert_eq!(panel.events(), (Vec::new(), false));
        host.did(UP, 1, TRIGGER, [0.5, 0.5]);
        assert_eq!((panel.events().0.len(), panel.events()), (1, (Vec::new(), true)));
        let _ = std::fs::remove_dir_all(folder);
    }
}
