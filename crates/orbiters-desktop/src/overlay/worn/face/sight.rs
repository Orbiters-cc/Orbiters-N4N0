//! What a headset sees of the person's face where its program leaves it for every other of this computer: a piece of memory with a name. It is
//! only ever looked at, so that it takes nothing from anybody, VRChat and VRCFaceTracking included.
//!
//! Virtual Desktop has eyes and face there. The signal beside it (`VirtualDesktop.BodyStateEvent`) is VRCFaceTracking's to wait for: whoever waits
//! for it takes it from the others, so this never does. The layout is that of Virtual Desktop's own module for VRCFaceTracking
//! (github.com/guygodin/VirtualDesktop.VRCFaceTracking, MIT). The Bigscreen Beyond's program has its eyes there.
use super::read::{self, both, float, meta, turned, weights, Seen};

/// `FaceState`: four bytes of what is there, 70 weights, two confidences, both eyes' validity, poses and confidences.
const BYTES: usize = 360;
/// The longest of them; a shorter one ends in nothing.
pub type Raw = [u8; BYTES];
const EYES: usize = 292;
const POSES: [usize; 2] = [296, 324];

/// None: this is not that layout (another version's), or nothing at all is seen.
fn virtual_desktop(raw: &Raw) -> Option<Seen> {
    let said = |at: usize| (raw[at] <= 1).then_some(raw[at] == 1);
    let (flags, lids, left, right) = (raw[0], said(1)?, said(EYES)?, said(EYES + 1)?);
    let mut out = meta(&weights(&raw[4..])?, flags & 1 != 0, lids, flags & 2 != 0);
    let look = |valid: bool, at: usize| {
        let q = [float(raw, at)?, float(raw, at + 4)?, float(raw, at + 8)?, float(raw, at + 12)?];
        turned(q).filter(|_| valid)
    };
    out.gaze = both([look(left, POSES[0]), look(right, POSES[1])]);
    out.anything().then_some(out)
}

/// Whoever has a face to show, looked at as often as somebody sees it.
pub struct Sight {
    #[cfg(windows)]
    memory: Option<memory::Memory>,
    name: &'static str,
    /// How much of it there is, and what it says.
    long: usize,
    says: fn(&Raw) -> Option<Seen>,
    last: Option<Box<Raw>>,
    /// Seconds since what is there last changed, and until it is looked for again.
    still: f32,
    wait: f32,
    seen: Option<Seen>,
}

impl Sight {
    /// A headset's eyes and lips never rest: what has not changed for this long is left over.
    const STOPPED: f32 = 0.35;
    /// Then it is let go of: held here, the memory of a program that ended would be found by its next start.
    const LEFT: f32 = 2.0;
    const AGAIN: f32 = 1.0;

    pub fn virtual_desktop() -> Self {
        Self::named("VirtualDesktop.BodyState")
    }
    pub fn beyond() -> Self {
        Self::of("VRCFTMemmapData", read::BEYOND, |raw| read::beyond(raw))
    }
    /// Virtual Desktop's, by another name.
    pub(super) fn named(name: &'static str) -> Self {
        Self::of(name, BYTES, virtual_desktop)
    }
    fn of(name: &'static str, long: usize, says: fn(&Raw) -> Option<Seen>) -> Self {
        Self {
            #[cfg(windows)]
            memory: None,
            name,
            long,
            says,
            last: None,
            still: 0.0,
            wait: 0.0,
            seen: None,
        }
    }

    /// Goes on by `dt` seconds. What is seen now: none where nobody tells it, or no more.
    pub fn look(&mut self, dt: f32) -> Option<&Seen> {
        self.still += dt;
        self.wait -= dt;
        match self.raw() {
            Some(raw) if self.last.as_deref() != Some(&raw) => {
                // (The first is no news: it may lie there since long ago.)
                let news = self.last.is_some();
                match &mut self.last {
                    Some(l) => **l = raw,
                    l => *l = Some(Box::new(raw)),
                }
                if news {
                    self.still = 0.0;
                    self.seen = (self.says)(&raw);
                }
            }
            Some(_) if self.still > Self::LEFT => self.let_go(),
            Some(_) => {}
            None => self.let_go(),
        }
        if self.still > Self::STOPPED {
            self.seen = None;
        }
        self.seen.as_ref()
    }

    pub fn let_go(&mut self) {
        #[cfg(windows)]
        if self.memory.take().is_some() {
            self.wait = Self::AGAIN;
        }
        self.last = None;
        self.seen = None;
        self.still = 0.0;
    }

    #[cfg(windows)]
    fn raw(&mut self) -> Option<Raw> {
        if self.memory.is_none() && self.wait <= 0.0 {
            self.wait = Self::AGAIN;
            self.still = 0.0;
            self.memory = memory::Memory::open(self.name, self.long);
        }
        self.memory.as_ref().map(memory::Memory::copy)
    }
    #[cfg(not(windows))]
    fn raw(&mut self) -> Option<Raw> {
        let _ = (self.name, self.long, self.wait);
        None
    }
}

#[cfg(windows)]
mod memory {
    use super::{Raw, BYTES};
    use orbiters_smooth::win::{
        wide, CloseHandle, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, VirtualQuery, FILE_MAP_READ, HANDLE, MEMORY_BASIC_INFORMATION,
    };

    /// Another program's memory, to read.
    pub struct Memory {
        handle: HANDLE,
        at: *const u64,
        words: usize,
    }
    // SAFETY: a view of shared memory that is only read, by whichever thread has this.
    unsafe impl Send for Memory {}

    impl Memory {
        pub fn open(name: &str, long: usize) -> Option<Self> {
            // SAFETY: a NUL-terminated name; read access alone is asked for, and what is refused answers zero.
            let handle = unsafe { OpenFileMappingW(FILE_MAP_READ, 0, wide(name).as_ptr()) };
            if handle == 0 {
                return None;
            }
            // SAFETY: the handle is a file mapping's; zero bytes is all of it.
            let at = unsafe { MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0) };
            let memory = Self { handle, at: at as *const u64, words: long.min(BYTES) / 8 };
            let mut about = MEMORY_BASIC_INFORMATION::zeroed();
            // SAFETY: an address to be asked about, and room for the answer.
            let known = !at.is_null() && unsafe { VirtualQuery(at, &mut about, size_of::<MEMORY_BASIC_INFORMATION>()) } != 0;
            (known && about.RegionSize >= long).then_some(memory)
        }

        /// As it is now. It is written while it is read: whole once two looks in a row are one.
        pub fn copy(&self) -> Raw {
            let once = || {
                // SAFETY: the view is at least so long and begins a page; the writer is another program, hence volatile.
                let words: [u64; BYTES / 8] = std::array::from_fn(|i| if i < self.words { unsafe { self.at.add(i).read_volatile() } } else { 0 });
                words
            };
            let mut last = once();
            for _ in 0..4 {
                let now = once();
                if now == last {
                    break;
                }
                last = now;
            }
            let mut out = [0; BYTES];
            out.chunks_exact_mut(8).zip(last).for_each(|(o, w)| o.copy_from_slice(&w.to_le_bytes()));
            out
        }
    }
    impl Drop for Memory {
        fn drop(&mut self) {
            // SAFETY: the view and the handle are this one's own.
            unsafe {
                if !self.at.is_null() {
                    UnmapViewOfFile(self.at.cast());
                }
                CloseHandle(self.handle);
            }
        }
    }
}

/// Somebody who writes a made-up face as Virtual Desktop would, under a name of a test's own.
#[cfg(all(windows, test))]
pub(super) mod pretend {
    use super::{Raw, BYTES};
    use orbiters_smooth::win::*;

    pub fn face(weights: &[(usize, f32)], flags: u8, look: Option<[f32; 4]>) -> Raw {
        let mut raw = [0; BYTES];
        (raw[0], raw[1]) = (flags, u8::from(flags != 0));
        weights.iter().for_each(|(i, w)| raw[4 + 4 * i..8 + 4 * i].copy_from_slice(&w.to_le_bytes()));
        if let Some(q) = look {
            (raw[super::EYES], raw[super::EYES + 1]) = (1, 1);
            for at in super::POSES {
                q.iter().enumerate().for_each(|(i, v)| raw[at + 4 * i..at + 4 * i + 4].copy_from_slice(&v.to_le_bytes()));
            }
        }
        raw
    }

    pub struct Streamer(HANDLE, *mut u8);
    impl Streamer {
        pub fn new(name: &str) -> Self {
            // SAFETY: memory without a file, under a name of the test's.
            unsafe {
                let h = CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE, 0, BYTES as u32, wide(name).as_ptr());
                assert_ne!(h, 0);
                Self(h, MapViewOfFile(h, FILE_MAP_WRITE, 0, 0, 0).cast())
            }
        }
        pub fn write(&self, raw: &Raw) {
            // SAFETY: the view is as long as this.
            unsafe { std::ptr::copy_nonoverlapping(raw.as_ptr(), self.1, BYTES) };
        }
    }
    impl Drop for Streamer {
        fn drop(&mut self) {
            // SAFETY: its own.
            unsafe {
                UnmapViewOfFile(self.1.cast());
                CloseHandle(self.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_character::glam::{Quat, Vec2};
    use orbiters_character::tracked::Key;

    fn raw(weights: &[(usize, f32)], flags: u8, lids: u8) -> Raw {
        let mut raw = [0; BYTES];
        (raw[0], raw[1]) = (flags, lids);
        weights.iter().for_each(|(i, w)| raw[4 + 4 * i..8 + 4 * i].copy_from_slice(&w.to_le_bytes()));
        raw
    }

    #[test]
    fn each_part_of_a_face_is_told_only_where_it_is_seen() {
        let all = [(24, 0.6), (50, 0.9), (32, 0.4), (12, 0.5), (28, 0.5), (59, 0.3), (61, 0.7), (55, 0.2), (63, 0.8), (68, 0.1)];
        let s = virtual_desktop(&raw(&all, 1, 0)).unwrap();
        assert!(s.mouth && !s.lids && s.gaze.is_none() && s.closed == [0.0; 2]);
        let t = s.told;
        assert_eq!((t[Key::JawOpen], t[Key::MouthClosed], t[Key::MouthCornerSlantLeft], t[Key::EyeWideLeft]), (0.6, 0.6, 0.4, 0.0));
        assert!((t[Key::MouthUpperUpLeft] - 0.5).abs() < 1e-6, "less the wrinkled nose");
        assert_eq!((t[Key::TongueOut], t[Key::TongueLeft]), (0.1, 0.0));
        let s = virtual_desktop(&raw(&all, 3, 1)).unwrap();
        assert_eq!((s.told[Key::TongueOut], s.told[Key::EyeWideLeft]), (0.8, 0.3));
        assert!((s.closed[0] - 0.75).abs() < 1e-6 && (s.told[Key::EyeSquintLeft] - 0.125).abs() < 1e-6);
    }

    #[test]
    fn eyes_look_where_they_are_turned() {
        let mut r = raw(&[], 0, 0);
        assert_eq!(virtual_desktop(&r), None, "nothing is seen");
        // The left one ten degrees to the right and none up, the right one unseen.
        let q = Quat::from_rotation_y(-10f32.to_radians());
        r[EYES] = 1;
        for (i, v) in q.to_array().into_iter().enumerate() {
            r[POSES[0] + 4 * i..POSES[0] + 4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        let g = virtual_desktop(&r).unwrap().gaze.unwrap();
        assert!(g[0].abs_diff_eq(Vec2::new(10.0, 0.0), 1e-3) && g[1] == g[0], "{g:?}");
        let q = Quat::from_rotation_x(15f32.to_radians());
        for (i, v) in q.to_array().into_iter().enumerate() {
            r[POSES[0] + 4 * i..POSES[0] + 4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        assert!(virtual_desktop(&r).unwrap().gaze.unwrap()[0].abs_diff_eq(Vec2::new(0.0, 15.0), 1e-3));
    }

    #[test]
    fn what_is_of_another_layout_is_left_alone() {
        assert_eq!(virtual_desktop(&raw(&[(3, f32::NAN)], 1, 1)), None);
        assert_eq!(virtual_desktop(&raw(&[(3, 40.0)], 1, 1)), None);
        assert_eq!(virtual_desktop(&raw(&[], 1, 7)), None);
    }

    #[cfg(windows)]
    #[test]
    fn a_face_comes_and_goes_with_who_writes_it() {
        const NAME: &str = "orbiters-test-face-comes-and-goes";
        let mut s = Sight::named(NAME);
        assert!(s.look(0.01).is_none());
        let from = pretend::Streamer::new(NAME);
        from.write(&pretend::face(&[(24, 0.5)], 1, None));
        s.look(0.5);
        assert!(s.look(0.6).is_none(), "what lies there may be old");
        from.write(&pretend::face(&[(24, 0.6)], 1, None));
        assert_eq!(s.look(0.01).unwrap().told[Key::JawOpen], 0.6);
        // It stops: within half a second nobody tells it, and soon the memory is let go of.
        let mut after = 0.0;
        while s.look(0.01).is_some() {
            after += 0.01;
        }
        assert!(after < 0.4, "{after}");
        for _ in 0..200 {
            s.look(0.01);
        }
        assert!(s.memory.is_none());
        // Again, from the start.
        for i in 0..150 {
            from.write(&pretend::face(&[(24, 0.3 + 0.001 * i as f32)], 1, None));
            s.look(0.01);
        }
        assert!(s.seen.is_some());
        // Its lenses covered: at once.
        from.write(&pretend::face(&[], 0, None));
        assert!(s.look(0.01).is_none());
    }
}
