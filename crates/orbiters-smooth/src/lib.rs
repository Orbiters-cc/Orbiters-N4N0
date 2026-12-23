//! Tracking smoothing for SteamVR, an equivalent of OVR-SmoothTracking: a SteamVR driver (`orbiters-smooth-driver`,
//! `driver_orbiters_smooth.dll`) sees every pose any driver gives SteamVR, eases the position and rotation of the
//! devices the app asks for and damps the velocities SteamVR predicts with, so trackers, controllers and the headset
//! jitter less. How strong it is comes per device index (0 leaves a device untouched).
//!
//! The app and the driver (inside `vrserver.exe`) share a small named memory, the [`ControlBlock`]
//! ([`CONTROL_NAME`]): the app creates it with [`Control::open_or_create`] and writes whether smoothing
//! is on and each device's strength; the driver opens it (again every second while it is missing), reads it without
//! locks (a sequence counter, [`ControlBlock::settings`]) and answers with a heartbeat ([`Control::driver_heartbeat`]).
//! The driver smooths nothing while the block is missing, off, of another version, or once the process that created
//! it has exited: smoothing lasts as long as the app that holds the [`Control`], so hold it in the long-lived process.
//!
//! [`install`] puts the driver where SteamVR finds it (`%LOCALAPPDATA%\Orbiters\SteamVR\drivers\orbiters_smooth`,
//! registered in `openvrpaths.vrpath`). SteamVR loads drivers only when it starts, so the app registers it once, at
//! its first start, and leaves it registered: loaded at every SteamVR start and doing nothing until the block says on,
//! the driver then follows every change live (as OVR-SmoothTracking's, which its setup puts in SteamVR's own drivers
//! folder). Only the very first registration, if SteamVR was already running, waits for SteamVR's next start. After
//! SteamVR crashes it starts in Safe Mode, which turns add-on drivers like this one off until the person turns them
//! on again (SteamVR, Settings, Startup / Shutdown, Manage Add-ons).
//!
//! Fast walk goes through the same driver: the SteamVR overlay writes how far it carried the person and how fast it
//! carries them now ([`WalkLink`]), and the driver adds that to every device's pose, after the smoothing. Moving the poses
//! rather than SteamVR's play space means another application's play space (OVR Advanced Settings' Space Drag and Turn)
//! adds to the walk. The session owns the last published translation. Two slots keep it readable through
//! an interrupted write, and a new driver session starts with neither slot belonging to it.

use std::sync::atomic::{fence, AtomicU32, AtomicU64, AtomicU8, Ordering};

pub mod calibrate;
mod control;
#[cfg(feature = "install")]
pub mod install;
pub mod jump;
pub mod lineup;
pub mod shake;
pub mod space;
#[doc(hidden)]
#[cfg(windows)]
pub mod win;

#[cfg(feature = "install")]
pub use control::words;
pub use control::{Control, Mapping, Refused, Shared, WalkLink};
#[cfg(feature = "install")]
pub use install::{install, installed, uninstall, AddOnState, Installation};

/// The named memory the app creates and the driver opens (this Windows session's namespace).
pub const CONTROL_NAME: &str = r"Local\OrbitersSmoothTrackingV2";
/// [`ControlBlock::magic`], once the block is set up: "OSMT".
pub const MAGIC: u32 = u32::from_le_bytes(*b"OSMT");
/// The layout's version. The driver smooths nothing with a block of another version.
pub const VERSION: u32 = 2;
/// SteamVR's device indices (`k_unMaxTrackedDeviceCount`).
pub const MAX_DEVICES: usize = 64;
/// A strength of 1 eases each pose over this time constant: a strength is a time constant in milliseconds over this.
pub const MAX_TIME_CONSTANT_MS: f32 = 120.0;
/// The driver counts as running while its heartbeat is at most this old.
pub const HEARTBEAT_TIMEOUT_MS: u64 = 3000;
/// The driver goes on at the walk's last speed this long after the overlay last wrote, then holds. Also the longest the
/// overlay counts for one of its turns: after a stall both agree on where the person is, so nothing jumps.
pub const WALK_COAST_MS: u32 = 50;
/// [`ControlBlock::driver_walk`]'s first bit: this driver moves poses for Fast walk. Its other bits count the poses it moved.
pub const DRIVER_WALKS: u32 = 1;

/// Maximum translation that can appear twice if a pose is read between the two
/// independent publications during a driver-to-preview handoff.
pub const HANDOFF_SLICE_M: f32 = 0.09;

/// The raw translation moved to the preview this frame and what stays on the driver.
pub fn handoff_slice(raw: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let length = raw[0].hypot(raw[1]).hypot(raw[2]);
    if length <= HANDOFF_SLICE_M {
        return (raw, [0.0; 3]);
    }
    let remaining = raw.map(|x| x - x * (HANDOFF_SLICE_M / length));
    ([0, 1, 2].map(|i| raw[i] - remaining[i]), remaining)
}

/// The memory shared by the app and the driver. Every field is an atomic: two processes read and write it at once.
///
/// The app writes the first part (`magic` last, once the rest is set up); the settings (`enabled`, `strengths`) are
/// written inside the `sequence` counter, odd while a write is under way, so a reader takes all of them from one
/// write. The driver writes the `driver_*` fields, on cache lines of their own.
#[repr(C, align(64))]
pub struct ControlBlock {
    /// [`MAGIC`] once set up.
    pub magic: AtomicU32,
    /// [`VERSION`].
    pub version: AtomicU32,
    /// `size_of::<ControlBlock>()`.
    pub size: AtomicU32,
    /// The process whose exit ends smoothing (the app that last opened the block).
    pub owner_pid: AtomicU32,
    /// Odd while the app writes the settings.
    pub sequence: AtomicU32,
    /// Smoothing on (1) or off (0).
    pub enabled: AtomicU32,
    /// Fast walk may go through the driver (1): it hooks SteamVR's poses for that too, while `walk_pid` runs.
    pub walk_on: AtomicU32,
    /// The process writing the walk (the SteamVR overlay): its exit ends input while the last translation stays in this SteamVR session.
    pub walk_pid: AtomicU32,
    walk_first: WalkSample,
    /// Each device index's strength, `f32` bits in `0.0..=1.0`.
    pub strengths: [AtomicU32; MAX_DEVICES],
    /// Bumped by the driver on each of SteamVR's frames.
    pub driver_heartbeat: AtomicU64,
    /// `GetTickCount64()` (milliseconds since Windows started, the same in every process) at the last heartbeat.
    pub driver_tick_ms: AtomicU64,
    /// Pose updates the driver has seen.
    pub driver_poses: AtomicU64,
    /// Pose updates it smoothed.
    pub driver_smoothed: AtomicU64,
    /// The layout version the driver was built with.
    pub driver_protocol: AtomicU32,
    /// SteamVR host interfaces whose pose updates it filters; 0: loaded but nothing hooked.
    pub driver_hooks: AtomicU32,
    /// `vrserver.exe`'s process.
    pub driver_pid: AtomicU32,
    /// 0 from a driver older than Fast walk's: see [`DRIVER_WALKS`].
    pub driver_walk: AtomicU32,
    /// The driver's version (its crate version), UTF-8, NUL padded.
    pub driver_version: [AtomicU8; 32],
    walk_second: WalkSample,
    /// Number of complete publications. The low bit selects the readable slot.
    walk_sequence: AtomicU32,
    /// Incremented on each driver start, even if the tray kept this mapping alive.
    walk_session: AtomicU32,
    sample_sessions: [AtomicU32; 2],
}

#[repr(C)]
struct WalkSample {
    at_us: AtomicU64,
    offset: [AtomicU32; 3],
    velocity: [AtomicU32; 3],
}

const _: () = assert!(std::mem::size_of::<ControlBlock>() == 448);

/// What the app asks for, as the driver reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub enabled: bool,
    pub strengths: [f32; MAX_DEVICES],
}

/// What the driver reports about itself.
#[derive(Clone, Copy, Debug)]
pub struct DriverReport<'a> {
    pub version: &'a str,
    pub hooks: u32,
    pub pid: u32,
    pub poses: u64,
    pub smoothed: u64,
    /// Poses it moved for Fast walk.
    pub walked: u64,
}

/// The driver, as the app sees it ([`Control::driver_heartbeat`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriverStatus {
    /// The driver's version (its crate version).
    pub version: String,
    /// The layout version it was built with; it smooths nothing when this is not [`VERSION`].
    pub protocol: u32,
    /// SteamVR host interfaces it filters; 0 means SteamVR loaded it but it could not hook anything.
    pub hooks: u32,
    /// `vrserver.exe`'s process.
    pub pid: u32,
    /// Its heartbeat counter.
    pub heartbeat: u64,
    /// Pose updates it has seen since SteamVR started.
    pub poses: u64,
    /// Pose updates it smoothed.
    pub smoothed: u64,
    /// It can move poses for Fast walk: false from a driver SteamVR loaded before this version.
    pub walk: bool,
    /// Poses it moved for Fast walk (wrapping).
    pub walked: u32,
}

/// Where Fast walk puts the person at a moment: added to every device's pose.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WalkNow {
    /// Metres in the raw tracking space.
    pub offset: [f32; 3],
    /// Metres a second in the raw tracking space.
    pub velocity: [f32; 3],
}

impl WalkNow {
    /// Nothing to add.
    pub fn is_zero(&self) -> bool {
        self.offset == [0.0; 3] && self.velocity == [0.0; 3]
    }

    /// Where the walk is `age_us` microseconds after it was written: on at its speed for [`WALK_COAST_MS`], then held. A
    /// moving walk between two of the overlay's turns so reaches each device whenever its pose comes, as a tracker's at
    /// 100 a second would otherwise lag the headset by up to 12 cm at full speed.
    pub fn after(&self, age_us: u64) -> WalkNow {
        let coast = u64::from(WALK_COAST_MS) * 1000;
        let seconds = age_us.min(coast) as f32 / 1_000_000.0;
        let velocity = if age_us >= coast { [0.0; 3] } else { self.velocity };
        WalkNow { offset: std::array::from_fn(|i| self.offset[i] + self.velocity[i] * seconds), velocity }
    }
}

/// A strength as stored: in `0.0..=1.0`, anything else (NaN included) clamped, NaN to 0.
pub fn sanitize_strength(s: f32) -> f32 {
    if s.is_nan() {
        0.0
    } else {
        s.clamp(0.0, 1.0)
    }
}

impl ControlBlock {
    /// Set up and of this layout: the only blocks the driver uses.
    pub fn is_valid(&self) -> bool {
        self.magic.load(Ordering::Acquire) == MAGIC
            && self.version.load(Ordering::Relaxed) == VERSION
            && self.size.load(Ordering::Relaxed) as usize == std::mem::size_of::<Self>()
    }

    /// The settings from one write, or `None` while the app is writing them (a few tries).
    pub fn settings(&self) -> Option<Settings> {
        for _ in 0..8 {
            let before = self.sequence.load(Ordering::Acquire);
            if before & 1 != 0 {
                std::hint::spin_loop();
                continue;
            }
            let enabled = self.enabled.load(Ordering::Relaxed) != 0;
            let mut strengths = [0.0f32; MAX_DEVICES];
            for (s, bits) in strengths.iter_mut().zip(&self.strengths) {
                *s = sanitize_strength(f32::from_bits(bits.load(Ordering::Relaxed)));
            }
            fence(Ordering::Acquire);
            if self.sequence.load(Ordering::Relaxed) == before {
                return Some(Settings { enabled, strengths });
            }
        }
        None
    }

    /// Writes settings inside the sequence counter. A counter that stays odd for 100 ms belongs to a writer that died
    /// mid-write: this one takes over from it.
    fn write_settings(&self, write: impl FnOnce(&Self)) {
        let since = std::time::Instant::now();
        let start = loop {
            let s = self.sequence.load(Ordering::Relaxed);
            if s & 1 == 0 {
                if self.sequence.compare_exchange_weak(s, s.wrapping_add(1), Ordering::Acquire, Ordering::Relaxed).is_ok() {
                    break s;
                }
            } else if since.elapsed() > std::time::Duration::from_millis(100) {
                // Keep it odd (s + 2) while this write runs, then even.
                if self.sequence.compare_exchange(s, s.wrapping_add(2), Ordering::Acquire, Ordering::Relaxed).is_ok() {
                    break s.wrapping_add(1);
                }
            } else {
                std::thread::yield_now();
            }
        };
        fence(Ordering::Release);
        write(self);
        self.sequence.store(start.wrapping_add(2), Ordering::Release);
    }

    pub fn walk_session(&self) -> u32 {
        self.walk_session.load(Ordering::Acquire)
    }

    /// The driver starts a new tracking space. Previous writers cannot publish into it.
    pub fn begin_walk_session(&self) {
        self.walk_session.fetch_add(1, Ordering::AcqRel);
    }

    /// Read only a fully published step from this driver session. A writer killed
    /// mid-step leaves the previous slot intact, including its coasting deadline.
    pub fn walk(&self, session: u32) -> Option<(WalkNow, u64)> {
        if session == 0 || session != self.walk_session() {
            return None;
        }
        loop {
            let seq = self.walk_sequence.load(Ordering::Acquire);
            let slot = (seq & 1) as usize;
            let sample = [&self.walk_first, &self.walk_second][slot];
            let belongs = self.sample_sessions[slot].load(Ordering::Relaxed) == session;
            let read = |cells: &[AtomicU32; 3]| std::array::from_fn(|i| f32::from_bits(cells[i].load(Ordering::Relaxed)));
            let walk = WalkNow { offset: read(&sample.offset), velocity: read(&sample.velocity) };
            let at = sample.at_us.load(Ordering::Relaxed);
            fence(Ordering::Acquire);
            if self.walk_sequence.load(Ordering::Relaxed) == seq {
                return belongs.then_some((walk, at));
            }
        }
    }

    /// Single overlay writer. Fill the inactive slot before publishing it.
    pub fn write_walk(&self, session: u32, walk: &WalkNow, now_us: u64) {
        if session == 0 || session != self.walk_session() || !walk.offset.iter().chain(&walk.velocity).all(|v| v.is_finite()) {
            return;
        }
        let next = self.walk_sequence.load(Ordering::Relaxed).wrapping_add(1);
        let slot = (next & 1) as usize;
        let sample = [&self.walk_first, &self.walk_second][slot];
        fence(Ordering::Release);
        for (cell, v) in sample.offset.iter().zip(walk.offset) {
            cell.store(v.to_bits(), Ordering::Relaxed);
        }
        for (cell, v) in sample.velocity.iter().zip(walk.velocity) {
            cell.store(v.to_bits(), Ordering::Relaxed);
        }
        sample.at_us.store(now_us, Ordering::Relaxed);
        self.sample_sessions[slot].store(session, Ordering::Relaxed);
        self.walk_sequence.store(next, Ordering::Release);
    }

    /// The driver's heartbeat, with what it reports. `tick_ms` is `GetTickCount64()`.
    pub fn report_driver(&self, report: &DriverReport, tick_ms: u64) {
        self.driver_protocol.store(VERSION, Ordering::Relaxed);
        self.driver_hooks.store(report.hooks, Ordering::Relaxed);
        self.driver_pid.store(report.pid, Ordering::Relaxed);
        self.driver_poses.store(report.poses, Ordering::Relaxed);
        self.driver_smoothed.store(report.smoothed, Ordering::Relaxed);
        self.driver_walk.store(DRIVER_WALKS | ((report.walked as u32) << 1), Ordering::Relaxed);
        let bytes = report.version.as_bytes();
        for (i, cell) in self.driver_version.iter().enumerate() {
            // The last byte stays NUL.
            let b = if i + 1 < self.driver_version.len() { bytes.get(i).copied().unwrap_or(0) } else { 0 };
            if cell.load(Ordering::Relaxed) != b {
                cell.store(b, Ordering::Relaxed);
            }
        }
        self.driver_heartbeat.fetch_add(1, Ordering::Relaxed);
        self.driver_tick_ms.store(tick_ms, Ordering::Release);
    }

    /// The driver, when its heartbeat is at most [`HEARTBEAT_TIMEOUT_MS`] old at `now_tick_ms` (`GetTickCount64()`).
    pub fn driver_status(&self, now_tick_ms: u64) -> Option<DriverStatus> {
        let tick = self.driver_tick_ms.load(Ordering::Acquire);
        if tick == 0 || now_tick_ms.saturating_sub(tick) > HEARTBEAT_TIMEOUT_MS {
            return None;
        }
        let bytes: Vec<u8> = self.driver_version.iter().map(|b| b.load(Ordering::Relaxed)).take_while(|&b| b != 0).collect();
        Some(DriverStatus {
            version: String::from_utf8_lossy(&bytes).into_owned(),
            protocol: self.driver_protocol.load(Ordering::Relaxed),
            hooks: self.driver_hooks.load(Ordering::Relaxed),
            pid: self.driver_pid.load(Ordering::Relaxed),
            heartbeat: self.driver_heartbeat.load(Ordering::Relaxed),
            poses: self.driver_poses.load(Ordering::Relaxed),
            smoothed: self.driver_smoothed.load(Ordering::Relaxed),
            walk: self.driver_walk.load(Ordering::Relaxed) & DRIVER_WALKS != 0,
            walked: self.driver_walk.load(Ordering::Relaxed) >> 1,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;

    #[test]
    fn layout_is_fixed() {
        assert_eq!(std::mem::align_of::<ControlBlock>(), 64);
        assert_eq!(offset_of!(ControlBlock, magic), 0);
        assert_eq!(offset_of!(ControlBlock, version), 4);
        assert_eq!(offset_of!(ControlBlock, size), 8);
        assert_eq!(offset_of!(ControlBlock, owner_pid), 12);
        assert_eq!(offset_of!(ControlBlock, sequence), 16);
        assert_eq!(offset_of!(ControlBlock, enabled), 20);
        assert_eq!(offset_of!(ControlBlock, walk_on), 24);
        assert_eq!(offset_of!(ControlBlock, walk_first), 32);
        assert_eq!(offset_of!(ControlBlock, strengths), 64);
        assert_eq!(offset_of!(ControlBlock, driver_heartbeat), 320);
        assert_eq!(offset_of!(ControlBlock, driver_tick_ms), 328);
        assert_eq!(offset_of!(ControlBlock, driver_poses), 336);
        assert_eq!(offset_of!(ControlBlock, driver_smoothed), 344);
        assert_eq!(offset_of!(ControlBlock, driver_protocol), 352);
        assert_eq!(offset_of!(ControlBlock, driver_hooks), 356);
        assert_eq!(offset_of!(ControlBlock, driver_pid), 360);
        assert_eq!(offset_of!(ControlBlock, driver_version), 368);
    }

    #[test]
    fn strengths_are_sanitized() {
        assert_eq!(sanitize_strength(f32::NAN), 0.0);
        assert_eq!(sanitize_strength(-1.0), 0.0);
        assert_eq!(sanitize_strength(2.0), 1.0);
        assert_eq!(sanitize_strength(0.25), 0.25);
        assert_eq!(sanitize_strength(f32::INFINITY), 1.0);
    }

    /// The walk at any moment after it was written: on at its speed, and held once the overlay has been quiet too long,
    /// at the very place the overlay will count when it comes back.
    #[test]
    fn a_walk_coasts_a_moment_and_holds() {
        let walk = WalkNow { offset: [1.0, 0.0, -2.0], velocity: [8.0, 0.0, 0.0] };
        assert_eq!(walk.after(0), walk);
        let later = walk.after(10_000);
        assert!((later.offset[0] - 1.08).abs() < 1e-5 && later.velocity == walk.velocity, "{later:?}");
        let held = walk.after(u64::from(WALK_COAST_MS) * 1000);
        assert!((held.offset[0] - 1.4).abs() < 1e-5 && held.velocity == [0.0; 3], "{held:?}");
        assert_eq!(walk.after(90_000_000).offset, held.offset, "however long");
        assert_eq!(walk.after(1u64 << 32), held, "a killed writer never starts coasting again");
        assert!(WalkNow::default().is_zero() && !walk.is_zero());
    }

    #[test]
    fn the_walk_is_read_whole_or_not_at_all() {
        let block: Box<ControlBlock> = unsafe { Box::new(std::mem::zeroed()) };
        let walk = WalkNow { offset: [1.0, 2.0, 3.0], velocity: [4.0, 5.0, 6.0] };
        block.begin_walk_session();
        let session = block.walk_session();
        block.write_walk(session, &walk, 77);
        assert_eq!(block.walk(session), Some((walk, 77)));
        // A process dies halfway through writing the inactive first slot.
        block.walk_first.offset[1].store(90f32.to_bits(), Ordering::Relaxed);
        assert_eq!(block.walk(session), Some((walk, 77)));
        block.write_walk(session, &walk, 78);
        assert_eq!(block.walk(session), Some((walk, 78)));
        block.write_walk(session, &WalkNow { offset: [f32::NAN; 3], ..walk }, 79);
        assert_eq!(block.walk(session), Some((walk, 78)), "invalid input preserves the last valid pose");
        block.begin_walk_session();
        block.write_walk(session, &walk, 80);
        assert_eq!(block.walk(block.walk_session()), None, "a late old writer cannot replay into a new SteamVR session");
    }

    /// A driver older than Fast walk writes nothing to its field: the app can tell, with the block's layout unchanged.
    #[test]
    fn an_older_driver_says_it_cannot_walk() {
        let block: Box<ControlBlock> = unsafe { Box::new(std::mem::zeroed()) };
        block.driver_tick_ms.store(1000, Ordering::Release);
        assert!(!block.driver_status(1000).unwrap().walk);
        block.report_driver(&DriverReport { version: "x", hooks: 1, pid: 1, poses: 0, smoothed: 0, walked: 9 }, 1000);
        let status = block.driver_status(1000).unwrap();
        assert!(status.walk);
        assert_eq!(status.walked, 9);
    }
}
