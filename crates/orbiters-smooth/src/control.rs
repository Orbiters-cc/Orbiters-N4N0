//! The control block in named shared memory: [`Mapping`] (both sides) and [`Control`] (the app).

use crate::{sanitize_strength, ControlBlock, DriverStatus, Settings, WalkNow, CONTROL_NAME, MAGIC, MAX_DEVICES, VERSION};
use std::io;
use std::sync::atomic::Ordering;
use std::sync::Mutex;

/// Why the control block cannot be used. The words for it are the app's ([`words`]): the driver, loaded by SteamVR, tells nobody anything, and one call of a translated text in what it
/// shares with the app put every translation of the app inside it (nine tenths of its 2.9 MB).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    NeedsWindows,
    /// Smaller than this version's.
    Smaller,
    /// Set up by another version, with this layout.
    OtherVersion(u32),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Refused {}

/// What went wrong with the control block, to show.
#[cfg(feature = "install")]
pub fn words(e: &io::Error) -> String {
    use orbiters_i18n::tr;
    match e.get_ref().and_then(|e| e.downcast_ref::<Refused>()) {
        Some(Refused::NeedsWindows) => tr("tracking smoothing needs Windows").to_owned(),
        Some(Refused::Smaller) => tr("the smoothing control block is smaller than this version's").to_owned(),
        Some(Refused::OtherVersion(layout)) => {
            tr!("the tracking smoothing control is in use by another version of Orbiters - N4N0 (layout {layout}, this one {version})", layout = layout, version = VERSION)
        }
        None => e.to_string(),
    }
}

/// A view of the [`ControlBlock`].
pub type Mapping = Shared<ControlBlock>;

/// A view of a `T` in named shared memory; unmapped and closed on drop. Every `T` here is made of atomics only.
pub struct Shared<T> {
    #[cfg(windows)]
    handle: crate::win::HANDLE,
    block: *const T,
    created: bool,
}

// SAFETY: the view stays mapped until drop and the block is made of atomics only.
unsafe impl<T: Sync> Send for Shared<T> {}
unsafe impl<T: Sync> Sync for Shared<T> {}

impl<T: Sync> Shared<T> {
    /// Creates the named block (zeroed) or, when it exists, opens it; [`Mapping::created`] tells which.
    pub fn create(name: &str) -> io::Result<Self> {
        #[cfg(windows)]
        {
            use crate::win::*;
            let wide_name = wide(name);
            let size = std::mem::size_of::<T>() as u32;
            // SAFETY: a page-file backed mapping (no file handle), default security, NUL-terminated name.
            let handle = unsafe { CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE, 0, size, wide_name.as_ptr()) };
            if handle == 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: right after the call that set it.
            let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
            Self::map(handle, !existed, FILE_MAP_READ | FILE_MAP_WRITE)
        }
        #[cfg(not(windows))]
        {
            let _ = name;
            Err(io::Error::new(io::ErrorKind::Unsupported, Refused::NeedsWindows))
        }
    }

    /// Opens an existing block for reading and writing (the driver). `name` is NUL-terminated UTF-16
    /// (`win::wide`), made once so that retrying allocates nothing.
    pub fn open(name: &[u16]) -> io::Result<Self> {
        if name.last() != Some(&0) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "the name must end with a NUL")); // i18n: not shown (a programming error: the names are built by this crate)
        }
        #[cfg(windows)]
        {
            use crate::win::*;
            // SAFETY: NUL-terminated name (checked above).
            let handle = unsafe { OpenFileMappingW(FILE_MAP_READ | FILE_MAP_WRITE, 0, name.as_ptr()) };
            if handle == 0 {
                return Err(io::Error::last_os_error());
            }
            Self::map(handle, false, FILE_MAP_READ | FILE_MAP_WRITE)
        }
        #[cfg(not(windows))]
        {
            Err(io::Error::new(io::ErrorKind::Unsupported, Refused::NeedsWindows))
        }
    }

    #[cfg(windows)]
    fn map(handle: crate::win::HANDLE, created: bool, access: u32) -> io::Result<Self> {
        use crate::win::*;
        let close = |e: io::Error| {
            // SAFETY: the handle opened by the caller, closed once here on failure.
            unsafe { CloseHandle(handle) };
            e
        };
        // SAFETY: a valid mapping handle; the whole mapping is mapped.
        let view = unsafe { MapViewOfFile(handle, access, 0, 0, 0) };
        if view.is_null() {
            return Err(close(io::Error::last_os_error()));
        }
        let mut info = MEMORY_BASIC_INFORMATION::zeroed();
        // SAFETY: querying the view just mapped.
        let ok = unsafe { VirtualQuery(view, &mut info, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) } != 0;
        if !ok || info.RegionSize < std::mem::size_of::<T>() {
            // SAFETY: the view mapped above.
            unsafe { UnmapViewOfFile(view) };
            return Err(close(io::Error::new(io::ErrorKind::InvalidData, Refused::Smaller)));
        }
        // Views start on an allocation granularity boundary (64 KB): aligned for the block.
        Ok(Self { handle, block: view as *const T, created })
    }

    /// The shared block.
    pub fn block(&self) -> &T {
        // SAFETY: mapped (at least the block's size, checked in `map`) until drop.
        unsafe { &*self.block }
    }

    /// Whether this call created the block (it was zeroed then).
    pub fn created(&self) -> bool {
        self.created
    }
}

impl<T> Drop for Shared<T> {
    fn drop(&mut self) {
        #[cfg(windows)]
        // SAFETY: the view and handle this mapping owns, released once.
        unsafe {
            crate::win::UnmapViewOfFile(self.block as *const _);
            crate::win::CloseHandle(self.handle);
        }
    }
}

#[cfg(windows)]
fn previous_driver(block: &ControlBlock, pid: u32, now: u64) -> bool {
    let tick = block.driver_tick_ms.load(Ordering::Acquire);
    block.magic.load(Ordering::Acquire) == MAGIC
        && block.version.load(Ordering::Relaxed) == 1
        && block.size.load(Ordering::Relaxed) == 448
        && pid != 0
        && block.driver_pid.load(Ordering::Relaxed) == pid
        && block.driver_heartbeat.load(Ordering::Relaxed) != 0
        && tick > 0
        && now.checked_sub(tick).is_some_and(|age| age <= crate::HEARTBEAT_TIMEOUT_MS)
}

/// The app's side of the control block: what smoothing does, and whether the driver runs.
///
/// The driver smooths only while the process that last opened the block runs; hold the `Control` in the process
/// that stays (the tray service), for as long as smoothing should work.
pub struct Control {
    mapping: Mapping,
    writer: Mutex<()>,
}

impl Control {
    /// Creates [`CONTROL_NAME`] (smoothing off, every strength 0), or opens it when another of the
    /// app's processes made it (keeping its settings), and makes this process its owner.
    pub fn open_or_create() -> io::Result<Control> {
        Self::open_or_create_named(CONTROL_NAME)
    }

    /// [`Control::open_or_create`] under another name (tests).
    pub fn open_or_create_named(name: &str) -> io::Result<Control> {
        let mapping = Mapping::create(name)?;
        let block = mapping.block();
        if block.magic.load(Ordering::Acquire) == MAGIC {
            if !block.is_valid() {
                return Err(io::Error::other(Refused::OtherVersion(block.version.load(Ordering::Relaxed))));
            }
        } else {
            // New (zeroed), or made by a process that exited before setting it up.
            block.version.store(VERSION, Ordering::Relaxed);
            block.size.store(std::mem::size_of::<ControlBlock>() as u32, Ordering::Relaxed);
            block.enabled.store(0, Ordering::Relaxed);
            for s in &block.strengths {
                s.store(0f32.to_bits(), Ordering::Relaxed);
            }
            let seq = block.sequence.load(Ordering::Relaxed);
            block.sequence.store(seq.wrapping_add(seq & 1), Ordering::Relaxed);
            block.magic.store(MAGIC, Ordering::Release);
        }
        #[cfg(windows)]
        block.owner_pid.store(crate::win::current_pid(), Ordering::Release);
        Ok(Control { mapping, writer: Mutex::new(()) })
    }

    /// The process whose exit ends smoothing (the one that last opened or claimed the block).
    pub fn owner_pid(&self) -> u32 {
        self.mapping.block().owner_pid.load(Ordering::Acquire)
    }

    /// Makes this process the block's owner again, should another one have opened it since (it ended, and the driver
    /// stopped smoothing with it). Returns whether it had to.
    pub fn claim(&self) -> bool {
        #[cfg(windows)]
        {
            let me = crate::win::current_pid();
            self.mapping.block().owner_pid.swap(me, Ordering::AcqRel) != me
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    fn write(&self, write: impl FnOnce(&ControlBlock)) {
        let _one_writer = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        self.mapping.block().write_settings(write);
    }

    /// Turns smoothing on or off for every device (the strengths stay).
    pub fn set_enabled(&self, on: bool) {
        self.write(|b| b.enabled.store(on as u32, Ordering::Relaxed));
    }

    /// Whether smoothing is on.
    pub fn enabled(&self) -> bool {
        self.mapping.block().enabled.load(Ordering::Relaxed) != 0
    }

    /// One device index's strength, `0.0` (untouched) to `1.0` (strongest), clamped. Indices past 63 are ignored.
    pub fn set_strength(&self, index: usize, strength: f32) {
        if index < MAX_DEVICES {
            self.write(|b| b.strengths[index].store(sanitize_strength(strength).to_bits(), Ordering::Relaxed));
        }
    }

    /// Every device index's strength at once (the driver sees all of them or none of them).
    pub fn set_all(&self, strengths: &[f32; MAX_DEVICES]) {
        self.write(|b| {
            for (cell, &s) in b.strengths.iter().zip(strengths) {
                cell.store(sanitize_strength(s).to_bits(), Ordering::Relaxed);
            }
        });
    }

    /// What the driver reads now.
    pub fn settings(&self) -> Settings {
        let _one_writer = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        let block = self.mapping.block();
        let mut strengths = [0.0; MAX_DEVICES];
        for (s, cell) in strengths.iter_mut().zip(&block.strengths) {
            *s = f32::from_bits(cell.load(Ordering::Relaxed));
        }
        Settings { enabled: block.enabled.load(Ordering::Relaxed) != 0, strengths }
    }

    /// Identify the previously shipped driver in the current vrserver. Only its
    /// unchanged header and heartbeat fields are read, never its settings or walk.
    #[cfg(windows)]
    pub fn previous_driver_running(pid: u32) -> bool {
        use crate::win::*;
        let name = wide(r"Local\OrbitersSmoothTracking");
        // SAFETY: NUL-terminated name, read access only.
        let handle = unsafe { OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr()) };
        handle != 0 && Mapping::map(handle, false, FILE_MAP_READ)
            .is_ok_and(|view| previous_driver(view.block(), pid, tick_ms()))
    }

    /// The driver, while it runs: its heartbeat moved in the last [`crate::HEARTBEAT_TIMEOUT_MS`]. `None` when SteamVR
    /// is not running, did not load the driver (not installed, installed after SteamVR started, or turned off by
    /// Safe Mode), or the driver is of a version that does not know this block.
    pub fn driver_heartbeat(&self) -> Option<DriverStatus> {
        #[cfg(windows)]
        {
            self.mapping.block().driver_status(crate::win::tick_ms())
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// The shared block itself.
    pub fn block(&self) -> &ControlBlock {
        self.mapping.block()
    }
}

/// The SteamVR overlay's side of the block: Fast walk's offset. The tray service owns the block and its settings; this
/// writes only the walk's fields, so that the two processes never meet.
pub struct WalkLink {
    session: u32,
    mapping: Mapping,
}

impl WalkLink {
    /// Opens the block the service made, preserving the session's carry, this process its writer. An error until the service made
    /// it (or everywhere but Windows, where the walk stays with the play space).
    pub fn open() -> io::Result<WalkLink> {
        Self::open_named(CONTROL_NAME)
    }

    /// [`WalkLink::open`] under another name (tests).
    pub fn open_named(name: &str) -> io::Result<WalkLink> {
        #[cfg(windows)]
        {
            let mapping = Mapping::open(&crate::win::wide(name))?;
            if !mapping.block().is_valid() {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "the control block is not set up yet")); // i18n: not shown
            }
            let link = WalkLink { session: mapping.block().walk_session(), mapping };
            link.mapping.block().walk_pid.store(crate::win::current_pid(), Ordering::Release);
            Ok(link)
        }
        #[cfg(not(windows))]
        {
            let _ = name;
            Err(io::Error::new(io::ErrorKind::Unsupported, "the driver needs Windows")) // i18n: not shown
        }
    }

    /// Fast walk may use the driver: it hooks SteamVR's poses from its next frame on, live.
    pub fn set_wanted(&self, on: bool) {
        self.mapping.block().walk_on.store(on as u32, Ordering::Release);
    }

    /// The driver now, as [`Control::driver_heartbeat`].
    pub fn driver(&self) -> Option<DriverStatus> {
        #[cfg(windows)]
        {
            self.mapping.block().driver_status(crate::win::tick_ms())
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// Bind subsequent writes to the driver observed on this overlay frame.
    pub fn sync_session(&mut self) -> u32 {
        self.session = self.mapping.block().walk_session();
        self.session
    }

    /// The translation a pose sees now, including the final bounded coast of a writer that quit.
    pub fn current(&self) -> WalkNow {
        #[cfg(windows)]
        if let Some((walk, at)) = self.mapping.block().walk(self.session) {
            return walk.after(crate::win::micros().saturating_sub(at));
        }
        WalkNow::default()
    }

    /// Where the walk is now, and how fast it goes on.
    pub fn send(&self, walk: &WalkNow) {
        #[cfg(windows)]
        self.mapping.block().write_walk(self.session, walk, crate::win::micros());
        #[cfg(not(windows))]
        let _ = walk;
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::{win, DriverReport};
    use std::sync::atomic::{AtomicBool, AtomicU32};
    use std::sync::Arc;

    #[test]
    fn only_a_fresh_previous_layout_heartbeat_from_this_vrserver_means_restart() {
        // SAFETY: zero is a valid initial value for each shared atomic field.
        let block: ControlBlock = unsafe { std::mem::zeroed() };
        block.magic.store(MAGIC, Ordering::Release);
        block.version.store(1, Ordering::Relaxed);
        block.size.store(448, Ordering::Relaxed);
        block.driver_pid.store(81, Ordering::Relaxed);
        block.driver_heartbeat.store(1, Ordering::Relaxed);
        block.driver_tick_ms.store(1000, Ordering::Release);
        assert!(previous_driver(&block, 81, 1100));
        assert!(!previous_driver(&block, 82, 1100));
        assert!(!previous_driver(&block, 81, 1001 + crate::HEARTBEAT_TIMEOUT_MS));
        block.version.store(VERSION, Ordering::Relaxed);
        assert!(!previous_driver(&block, 81, 1100));
    }

    /// VRR-47: one translated text in what the driver is made of put the app's whole catalogue, and a JSON reader, inside SteamVR. Only [`words`], which the driver never calls, has any.
    #[test]
    fn the_driver_s_side_has_no_translations() {
        let (control, lib, win) = (include_str!("control.rs"), include_str!("lib.rs"), include_str!("win.rs"));
        let code = control.split("#[cfg(all(test, windows))]").next().unwrap();
        assert_eq!(code.matches("orbiters_i18n").count(), 1, "in `words` alone");
        assert!(!lib.contains("orbiters_i18n") && !win.contains("orbiters_i18n"));
        assert_eq!(words(&io::Error::other(Refused::OtherVersion(7))), "the tracking smoothing control is in use by another version of Orbiters - N4N0 (layout 7, this one 2)");
        assert_eq!(words(&io::Error::other("what Windows said")), "what Windows said");
    }

    fn unique_name(what: &str) -> String {
        static N: AtomicU32 = AtomicU32::new(0);
        format!(r"Local\OrbitersSmoothTest-{what}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))
    }

    #[test]
    fn round_trip_through_a_second_view() {
        let name = unique_name("round-trip");
        let control = Control::open_or_create_named(&name).unwrap();
        let driver = Mapping::open(&win::wide(&name)).unwrap();
        assert!(!driver.created());
        let block = driver.block();
        assert!(block.is_valid());
        assert_eq!(block.owner_pid.load(Ordering::Relaxed), std::process::id());
        assert_eq!(block.settings(), Some(Settings { enabled: false, strengths: [0.0; MAX_DEVICES] }));

        control.set_enabled(true);
        control.set_strength(3, 0.5);
        control.set_strength(70, 1.0);
        control.set_strength(4, f32::NAN);
        control.set_strength(5, 7.0);
        let s = block.settings().unwrap();
        assert!(s.enabled);
        assert_eq!((s.strengths[3], s.strengths[4], s.strengths[5]), (0.5, 0.0, 1.0));
        assert_eq!(s, control.settings());

        let mut all = [0.25f32; MAX_DEVICES];
        all[0] = 0.0;
        all[63] = -3.0;
        control.set_all(&all);
        let s = block.settings().unwrap();
        assert_eq!(s.strengths[0], 0.0);
        assert_eq!(s.strengths[1], 0.25);
        assert_eq!(s.strengths[63], 0.0);
        control.set_enabled(false);
        assert!(!block.settings().unwrap().enabled);
        assert_eq!(block.settings().unwrap().strengths[1], 0.25, "turning off keeps the strengths");

        // A second app process keeps the settings and becomes the owner.
        let again = Control::open_or_create_named(&name).unwrap();
        assert_eq!(again.settings().strengths[1], 0.25);
    }

    #[test]
    fn the_app_claims_the_block_back() {
        let name = unique_name("claim");
        let control = Control::open_or_create_named(&name).unwrap();
        assert_eq!(control.owner_pid(), std::process::id());
        assert!(!control.claim(), "already its own");
        // Another process opened it (and, say, ended): the app takes it back on its next look.
        control.block().owner_pid.store(4242, Ordering::Release);
        assert!(control.claim());
        assert_eq!(control.owner_pid(), std::process::id());
    }

    #[test]
    fn heartbeat_reports_the_driver() {
        let name = unique_name("heartbeat");
        let control = Control::open_or_create_named(&name).unwrap();
        assert_eq!(control.driver_heartbeat(), None);
        let driver = Mapping::open(&win::wide(&name)).unwrap();
        let report = DriverReport { version: "1.2.3-test", hooks: 2, pid: 1234, walked: 0, poses: 10, smoothed: 7 };
        driver.block().report_driver(&report, win::tick_ms());
        let status = control.driver_heartbeat().unwrap();
        assert_eq!(status.version, "1.2.3-test");
        assert_eq!((status.protocol, status.hooks, status.pid, status.poses, status.smoothed, status.heartbeat), (VERSION, 2, 1234, 10, 7, 1));
        // A heartbeat older than the timeout is a driver that stopped.
        driver.block().report_driver(&report, win::tick_ms().saturating_sub(crate::HEARTBEAT_TIMEOUT_MS + 1000));
        assert_eq!(control.driver_heartbeat(), None);
        // A version too long for the block is cut, never unterminated.
        let long = "x".repeat(80);
        driver.block().report_driver(&DriverReport { version: &long, ..report }, win::tick_ms());
        assert_eq!(control.driver_heartbeat().unwrap().version.len(), 31);
    }

    #[test]
    fn open_fails_when_missing_and_accepts_only_this_layout() {
        let name = unique_name("missing");
        assert!(Mapping::open(&win::wide(&name)).is_err());
        assert!(Mapping::open(&[b'x' as u16]).is_err(), "names without a NUL are refused");

        let control = Control::open_or_create_named(&name).unwrap();
        let block = control.block();
        block.version.store(VERSION + 1, Ordering::Relaxed);
        assert!(!block.is_valid());
        assert!(Control::open_or_create_named(&name).is_err(), "another version's block is not taken over");
        block.version.store(VERSION, Ordering::Relaxed);
        assert!(block.is_valid());
    }

    #[test]
    fn readers_never_see_half_a_write() {
        let name = unique_name("seqlock");
        let control = Arc::new(Control::open_or_create_named(&name).unwrap());
        let reader = Mapping::open(&win::wide(&name)).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let writer = {
            let (control, stop) = (control.clone(), stop.clone());
            std::thread::spawn(move || {
                let mut i = 0u32;
                while !stop.load(Ordering::Relaxed) {
                    let v = (i % 100) as f32 / 100.0;
                    control.set_all(&[v; MAX_DEVICES]);
                    i += 1;
                }
                i
            })
        };
        let (mut seen, mut busy) = (0, 0);
        let until = std::time::Instant::now() + std::time::Duration::from_millis(300);
        while std::time::Instant::now() < until {
            match reader.block().settings() {
                Some(s) => {
                    assert!(s.strengths.iter().all(|&x| x == s.strengths[0]), "a torn read: {:?}", s.strengths);
                    seen += 1;
                }
                None => busy += 1,
            }
        }
        stop.store(true, Ordering::Relaxed);
        let writes = writer.join().unwrap();
        assert!(writes > 100 && seen > 100, "writes {writes}, reads {seen}, busy {busy}");
    }

    #[test]
    fn a_writer_that_died_mid_write_is_taken_over() {
        let name = unique_name("dead-writer");
        let control = Control::open_or_create_named(&name).unwrap();
        // As if a writer died with the counter odd.
        control.block().sequence.fetch_add(1, Ordering::Relaxed);
        assert_eq!(control.block().settings(), None);
        control.set_strength(0, 1.0);
        assert_eq!(control.block().sequence.load(Ordering::Relaxed) & 1, 0);
        assert_eq!(control.block().settings().unwrap().strengths[0], 1.0);
    }

    #[test]
    fn the_overlay_writes_the_walk_beside_what_the_service_owns() {
        let name = unique_name("walk");
        assert!(WalkLink::open_named(&name).is_err(), "before the service made the block");
        let control = Control::open_or_create_named(&name).unwrap();
        control.set_enabled(true);
        control.block().begin_walk_session();
        let link = WalkLink::open_named(&name).unwrap();
        assert_eq!(control.block().walk_pid.load(Ordering::Relaxed), std::process::id());
        link.set_wanted(true);
        assert_eq!(control.block().walk_on.load(Ordering::Relaxed), 1);
        let walk = WalkNow { offset: [1.0, 0.0, 2.0], velocity: [3.0, 0.0, 0.0] };
        link.send(&walk);
        assert_eq!(control.block().walk(control.block().walk_session()).unwrap().0, walk);
        assert!(control.settings().enabled, "the service's own stays");
        // Closing and reconnecting both preserve the last publication.
        drop(link);
        let replacement = WalkLink::open_named(&name).unwrap();
        assert_eq!(control.block().walk(replacement.session).unwrap().0, walk);
    }
}
