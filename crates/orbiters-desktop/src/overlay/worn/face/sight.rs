//! What a headset sees of the person's face, read where Virtual Desktop leaves it for every program of this computer: a piece of memory with a
//! name. It is only ever looked at. The signal beside it (`VirtualDesktop.BodyStateEvent`) is VRCFaceTracking's to wait for: whoever waits for
//! it takes it from the others, so this never does. The layout is that of Virtual Desktop's own module for VRCFaceTracking
//! (github.com/guygodin/VirtualDesktop.VRCFaceTracking, MIT), and what each number means is taken as that module and VRCFaceTracking take it.
use orbiters_character::glam::{Quat, Vec2};
use orbiters_character::tracked::{Key, Told};

/// `FaceState`: four bytes of what is there, 70 weights, two confidences, both eyes' validity, poses and confidences.
pub const BYTES: usize = 360;
pub type Raw = [u8; BYTES];
const WEIGHTS: usize = 70;
const EYES: usize = 292;
const POSES: [usize; 2] = [296, 324];

/// A face at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seen {
    pub told: Told,
    /// The lower half is in `told`.
    pub mouth: bool,
    /// The brows and lids are, and how far each eye is closed (left, right).
    pub lids: bool,
    pub closed: [f32; 2],
    /// Where both look from straight ahead, degrees (right, up).
    pub gaze: Option<[Vec2; 2]>,
}

impl Seen {
    pub fn anything(&self) -> bool {
        self.mouth || self.lids || self.gaze.is_some()
    }
}

/// None: this is not that layout (another version's), or nothing at all is seen.
pub fn read(raw: &Raw) -> Option<Seen> {
    use Key::*;
    let float = |at: usize| f32::from_le_bytes([raw[at], raw[at + 1], raw[at + 2], raw[at + 3]]);
    let said = |at: usize| (raw[at] <= 1).then_some(raw[at] == 1);
    let (flags, lids, left, right) = (raw[0], said(1)?, said(EYES)?, said(EYES + 1)?);
    let mut w = [0.0f32; WEIGHTS];
    for (i, w) in w.iter_mut().enumerate() {
        let v = float(4 + 4 * i);
        if !(-0.05..=2.0).contains(&v) {
            return None;
        }
        *w = v.clamp(0.0, 1.0);
    }
    let mut out = Seen { mouth: flags & 1 != 0, lids, ..Seen::default() };
    let t = &mut out.told;
    if lids {
        out.closed = [12, 13].map(|i| (w[i] + w[i] * w[i + 16]).min(1.0));
        for (k, i) in [
            (EyeWideLeft, 59),
            (EyeWideRight, 60),
            (EyeSquintLeft, 28),
            (EyeSquintRight, 29),
            (BrowInnerUpLeft, 22),
            (BrowInnerUpRight, 23),
            (BrowOuterUpLeft, 57),
            (BrowOuterUpRight, 58),
            (BrowPinchLeft, 0),
            (BrowLowererLeft, 0),
            (BrowPinchRight, 1),
            (BrowLowererRight, 1),
        ] {
            t[k] = w[i];
        }
        // (A closed eye is no narrow one: its lids would go through each other.)
        t[EyeSquintLeft] *= 1.0 - out.closed[0];
        t[EyeSquintRight] *= 1.0 - out.closed[1];
    }
    if out.mouth {
        for (k, i) in [
            (JawOpen, 24),
            (JawLeft, 25),
            (JawRight, 26),
            (JawForward, 27),
            (MouthUpperLeft, 53),
            (MouthLowerLeft, 53),
            (MouthUpperRight, 54),
            (MouthLowerRight, 54),
            (MouthCornerPullLeft, 32),
            (MouthCornerSlantLeft, 32),
            (MouthCornerPullRight, 33),
            (MouthCornerSlantRight, 33),
            (MouthFrownLeft, 30),
            (MouthFrownRight, 31),
            (MouthLowerDownLeft, 51),
            (MouthLowerDownRight, 52),
            (MouthRaiserUpper, 9),
            (MouthRaiserLower, 8),
            (MouthDimpleLeft, 10),
            (MouthDimpleRight, 11),
            (MouthTightenerLeft, 48),
            (MouthTightenerRight, 49),
            (MouthPressLeft, 38),
            (MouthPressRight, 39),
            (MouthStretchLeft, 42),
            (MouthStretchRight, 43),
            (LipPuckerUpperLeft, 40),
            (LipPuckerLowerLeft, 40),
            (LipPuckerUpperRight, 41),
            (LipPuckerLowerRight, 41),
            (LipFunnelLowerLeft, 34),
            (LipFunnelUpperLeft, 35),
            (LipFunnelLowerRight, 36),
            (LipFunnelUpperRight, 37),
            (CheekPuffLeft, 2),
            (CheekPuffRight, 3),
            (CheekSuckLeft, 6),
            (CheekSuckRight, 7),
            (CheekSquintLeft, 4),
            (CheekSquintRight, 5),
            (NoseSneerLeft, 55),
            (NoseSneerRight, 56),
        ] {
            t[k] = w[i];
        }
        // Lips together are only that while the jaw is open.
        t[MouthClosed] = w[50].min(w[24]);
        for (up, deep, suck, sucked, down, lower, raised, wrinkled, below) in [
            (MouthUpperUpLeft, MouthUpperDeepenLeft, LipSuckUpperLeft, 45, MouthLowerDownLeft, LipSuckLowerLeft, 61, 55, 44),
            (MouthUpperUpRight, MouthUpperDeepenRight, LipSuckUpperRight, 47, MouthLowerDownRight, LipSuckLowerRight, 62, 56, 46),
        ] {
            // A wrinkled nose is taken for a raised lip too.
            let lip = (w[raised] - w[wrinkled]).max(0.0);
            (t[up], t[deep]) = (lip, lip);
            t[suck] = (1.0 - w[raised].powf(1.0 / 6.0)).min(w[sucked]) * (1.0 - lip);
            t[lower] = w[below] * (1.0 - t[down]);
        }
        if flags & 2 != 0 {
            (t[TongueOut], t[TongueLeft], t[TongueRight], t[TongueUp], t[TongueDown]) = (w[63], w[64], w[65], w[66], w[67]);
        } else {
            (t[TongueOut], t[TongueCurlUp]) = (w[68], w[64]);
        }
    }
    let look = |valid: bool, at: usize| {
        let q = Quat::from_xyzw(float(at), float(at + 4), float(at + 8), float(at + 12));
        // (+X right, +Y up and -Z ahead: a turn to the left and one up count up.)
        (valid && (0.8..1.2).contains(&q.length_squared())).then(|| {
            let q = q.normalize();
            let right = (2.0 * (q.x * q.z - q.w * q.y)).clamp(-1.0, 1.0).asin();
            let up = (2.0 * (q.y * q.z + q.w * q.x)).atan2(q.w * q.w - q.x * q.x - q.y * q.y + q.z * q.z);
            Vec2::new(right.to_degrees(), up.to_degrees())
        })
    };
    let eyes = [look(left, POSES[0]), look(right, POSES[1])];
    // One that is not seen goes with the other.
    out.gaze = eyes[0].or(eyes[1]).map(|e| [eyes[0].unwrap_or(e), eyes[1].unwrap_or(e)]).filter(|g| g.iter().all(|g| g.is_finite()));
    out.anything().then_some(out)
}

/// Whoever has a face to show, looked at as often as somebody sees it.
pub struct Sight {
    #[cfg(windows)]
    memory: Option<memory::Memory>,
    name: &'static str,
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

    pub fn new() -> Self {
        Self::named("VirtualDesktop.BodyState")
    }
    pub(super) fn named(name: &'static str) -> Self {
        Self {
            #[cfg(windows)]
            memory: None,
            name,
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
                    self.seen = read(&raw);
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
            self.memory = memory::Memory::open(self.name);
        }
        self.memory.as_ref().map(memory::Memory::copy)
    }
    #[cfg(not(windows))]
    fn raw(&mut self) -> Option<Raw> {
        let _ = (self.name, self.wait);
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
    }
    // SAFETY: a view of shared memory that is only read, by whichever thread has this.
    unsafe impl Send for Memory {}

    impl Memory {
        pub fn open(name: &str) -> Option<Self> {
            // SAFETY: a NUL-terminated name; read access alone is asked for, and what is refused answers zero.
            let handle = unsafe { OpenFileMappingW(FILE_MAP_READ, 0, wide(name).as_ptr()) };
            if handle == 0 {
                return None;
            }
            // SAFETY: the handle is a file mapping's; zero bytes is all of it.
            let at = unsafe { MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0) };
            let memory = Self { handle, at: at as *const u64 };
            let mut about = MEMORY_BASIC_INFORMATION::zeroed();
            // SAFETY: an address to be asked about, and room for the answer.
            let known = !at.is_null() && unsafe { VirtualQuery(at, &mut about, size_of::<MEMORY_BASIC_INFORMATION>()) } != 0;
            (known && about.RegionSize >= BYTES).then_some(memory)
        }

        /// As it is now. It is written while it is read: whole once two looks in a row are one.
        pub fn copy(&self) -> Raw {
            let once = || {
                // SAFETY: the view is at least so long and begins a page; the writer is another program, hence volatile.
                let words: [u64; BYTES / 8] = std::array::from_fn(|i| unsafe { self.at.add(i).read_volatile() });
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

    fn raw(weights: &[(usize, f32)], flags: u8, lids: u8) -> Raw {
        let mut raw = [0; BYTES];
        (raw[0], raw[1]) = (flags, lids);
        weights.iter().for_each(|(i, w)| raw[4 + 4 * i..8 + 4 * i].copy_from_slice(&w.to_le_bytes()));
        raw
    }

    #[test]
    fn each_part_of_a_face_is_told_only_where_it_is_seen() {
        let all = [(24, 0.6), (50, 0.9), (32, 0.4), (12, 0.5), (28, 0.5), (59, 0.3), (61, 0.7), (55, 0.2), (63, 0.8), (68, 0.1)];
        let s = read(&raw(&all, 1, 0)).unwrap();
        assert!(s.mouth && !s.lids && s.gaze.is_none() && s.closed == [0.0; 2]);
        let t = s.told;
        assert_eq!((t[Key::JawOpen], t[Key::MouthClosed], t[Key::MouthCornerSlantLeft], t[Key::EyeWideLeft]), (0.6, 0.6, 0.4, 0.0));
        assert!((t[Key::MouthUpperUpLeft] - 0.5).abs() < 1e-6, "less the wrinkled nose");
        assert_eq!((t[Key::TongueOut], t[Key::TongueLeft]), (0.1, 0.0));
        let s = read(&raw(&all, 3, 1)).unwrap();
        assert_eq!((s.told[Key::TongueOut], s.told[Key::EyeWideLeft]), (0.8, 0.3));
        assert!((s.closed[0] - 0.75).abs() < 1e-6 && (s.told[Key::EyeSquintLeft] - 0.125).abs() < 1e-6);
    }

    #[test]
    fn eyes_look_where_they_are_turned() {
        let mut r = raw(&[], 0, 0);
        assert_eq!(read(&r), None, "nothing is seen");
        // The left one ten degrees to the right and none up, the right one unseen.
        let q = Quat::from_rotation_y(-10f32.to_radians());
        r[EYES] = 1;
        for (i, v) in q.to_array().into_iter().enumerate() {
            r[POSES[0] + 4 * i..POSES[0] + 4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        let g = read(&r).unwrap().gaze.unwrap();
        assert!(g[0].abs_diff_eq(Vec2::new(10.0, 0.0), 1e-3) && g[1] == g[0], "{g:?}");
        let q = Quat::from_rotation_x(15f32.to_radians());
        for (i, v) in q.to_array().into_iter().enumerate() {
            r[POSES[0] + 4 * i..POSES[0] + 4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        assert!(read(&r).unwrap().gaze.unwrap()[0].abs_diff_eq(Vec2::new(0.0, 15.0), 1e-3));
    }

    #[test]
    fn what_is_of_another_layout_is_left_alone() {
        assert_eq!(read(&raw(&[(3, f32::NAN)], 1, 1)), None);
        assert_eq!(read(&raw(&[(3, 40.0)], 1, 1)), None);
        assert_eq!(read(&raw(&[], 1, 7)), None);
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
