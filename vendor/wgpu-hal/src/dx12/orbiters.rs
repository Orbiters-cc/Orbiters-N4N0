//! Orbiters - N4N0 (batch 1230, see ORBITERS.md): two things a process may ask of the DX12 backend before it makes an
//! instance, for the window's start.
//!
//! - [`expose_only_once`]: the next listing of adapters exposes only those a filter keeps. Exposing an adapter makes a D3D12
//!   device on its GPU to read what it can do: the window, which draws on one GPU, made one on every GPU of the computer.
//!   When the filter keeps none, every adapter is exposed as before.
//! - [`make_device_early`]: the D3D12 device of the GPU the window draws on is made now, on a thread of its own, while
//!   the process does what comes before its instance. D3D12 makes one device per GPU in a process and gives it again to
//!   whoever asks while it lives: the instance's listing then finds it made (its ~100 ms are no longer on the way).
//! - [`keep_compiled_shaders`]: what FXC compiles is kept in a folder and read back the next time the same source is
//!   compiled the same way (the key is the HLSL text, its entry point, its target and the compile flags). FXC took about
//!   200 ms of every window start for the same shaders.

use alloc::{boxed::Box, string::String, vec::Vec};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// What DXGI says of an adapter before anything is made on it.
#[derive(Clone, Debug)]
pub struct AdapterDesc {
    pub vendor: u32,
    pub device: u32,
    pub sub_sys: u32,
    pub revision: u32,
    /// DXGI_ADAPTER_FLAG_SOFTWARE (WARP).
    pub software: bool,
    pub name: String,
    /// DXGI's number of it while the computer runs, the high part above the low one.
    pub luid: u64,
}

std::thread_local! {
    static FIRST: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
}

/// The next device this thread opens has a queue of high priority: its pictures come before what else the programs' ordinary queues ask of the card
/// (one device only: it takes the wish).
pub fn next_queue_first() {
    FIRST.with(|f| f.set(true));
}

pub(super) fn take_queue_first() -> bool {
    FIRST.with(|f| f.replace(false))
}

static ROOM_BEHIND: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The window's pictures go to the upper one of the two trees DirectComposition has for a window, so that the process can have one of its own
/// under them (what is behind a see-through window, blurred). Asked before the first surface is configured.
pub fn leave_room_behind() {
    ROOM_BEHIND.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub(super) fn is_room_behind() -> bool {
    ROOM_BEHIND.load(std::sync::atomic::Ordering::Relaxed)
}

type Filter = Box<dyn Fn(&AdapterDesc) -> bool + Send + Sync>;

static COMPILED: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// The shaders this process compiled that [`keep_compiled_shaders`] had not kept from before.
pub fn compiled_anew() -> u32 {
    COMPILED.load(core::sync::atomic::Ordering::Relaxed)
}

pub(super) fn compiled_one() {
    COMPILED.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
}

/// What a swap chain the system refused is told as: a computer short of memory by its code (it passes: the app's log keeps such a line and makes no
/// report of it), anything else as `what`.
pub(super) fn refused(err: &windows::core::Error, what: &'static str) -> crate::SurfaceError {
    crate::SurfaceError::Other(if no_memory(err) { "no memory for the window's pictures (0x8007000E)" } else { what })
}

pub(super) fn no_memory(err: &windows::core::Error) -> bool {
    err.code() == windows::Win32::Foundation::E_OUTOFMEMORY
}

/// What DXGI says of `raw`.
pub(super) fn describe(raw: &crate::auxil::dxgi::factory::DxgiAdapter) -> Option<AdapterDesc> {
    use windows::Win32::Graphics::Dxgi;
    let desc = unsafe { raw.GetDesc2() }.ok()?;
    let len = desc.Description.iter().position(|c| *c == 0).unwrap_or(desc.Description.len());
    Some(AdapterDesc {
        vendor: desc.VendorId,
        device: desc.DeviceId,
        sub_sys: desc.SubSysId,
        revision: desc.Revision,
        software: Dxgi::DXGI_ADAPTER_FLAG(desc.Flags as i32).contains(Dxgi::DXGI_ADAPTER_FLAG_SOFTWARE),
        name: String::from_utf16_lossy(&desc.Description[..len]),
        luid: (u64::from(desc.AdapterLuid.HighPart as u32) << 32) | u64::from(desc.AdapterLuid.LowPart),
    })
}

/// The device made early, and the library it came from, held until [`let_go_early_device`].
struct Early {
    _device: windows::Win32::Graphics::Direct3D12::ID3D12Device,
    _lib: super::D3D12Lib,
}

// SAFETY: a D3D12 device is free-threaded; the library is a loaded module's handle.
unsafe impl Send for Early {}

static EARLY: Mutex<Option<Early>> = Mutex::new(None);

/// Makes, on a thread of its own, the D3D12 device of the first hardware adapter `keep` keeps (nothing when it keeps
/// none), and holds it until [`let_go_early_device`]. Only for an instance without the debug layer: enabled after a device
/// is made, the debug layer removes it.
pub fn make_device_early(keep: impl Fn(&AdapterDesc) -> bool + Send + 'static) {
    let _ = std::thread::Builder::new().name("d3d12-early".into()).spawn(move || {
        let Ok((_dxgi, factory)) = crate::auxil::dxgi::factory::create_factory(wgt::InstanceFlags::empty()) else { return };
        let adapters = crate::auxil::dxgi::factory::enumerate_adapters(factory);
        let Some(adapter) = adapters.iter().find(|raw| describe(raw).is_some_and(|d| !d.software && keep(&d))) else { return };
        let Ok(lib) = super::D3D12Lib::new() else { return };
        if let Ok(device) = lib.create_device(adapter, windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0) {
            *EARLY.lock().unwrap_or_else(|p| p.into_inner()) = Some(Early { _device: device, _lib: lib });
        }
    });
}

/// The device made early is no longer held here (once the instance has its own, the same one).
pub fn let_go_early_device() {
    EARLY.lock().unwrap_or_else(|p| p.into_inner()).take();
}

static FILTER: Mutex<Option<Filter>> = Mutex::new(None);

/// The next DX12 listing of adapters (one only: it takes the filter) exposes only those `keep` keeps, or all when it keeps
/// none.
pub fn expose_only_once(keep: impl Fn(&AdapterDesc) -> bool + Send + Sync + 'static) {
    *FILTER.lock().unwrap_or_else(|p| p.into_inner()) = Some(Box::new(keep));
}

pub(super) fn take_filter() -> Option<Filter> {
    FILTER.lock().unwrap_or_else(|p| p.into_inner()).take()
}

static SHADERS: OnceLock<PathBuf> = OnceLock::new();

/// From now on, what FXC compiles in this process is kept in `dir` and read back from it (the first call decides).
pub fn keep_compiled_shaders(dir: PathBuf) {
    let _ = SHADERS.set(dir);
}

/// FNV-1a over `parts`, with each part's length: two of them, seeded apart, make the 128-bit key.
fn key(parts: &[&[u8]]) -> String {
    let fnv = |mut h: u64| {
        for p in parts {
            for b in (p.len() as u64).to_le_bytes().iter().chain(p.iter()) {
                h ^= u64::from(*b);
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        h
    };
    alloc::format!("{:016x}{:016x}", fnv(0xcbf2_9ce4_8422_2325), fnv(0x6c62_272e_07bb_0142))
}

/// Whether `bytes` is a whole DXBC container (its magic and the size its header says).
fn whole(bytes: &[u8]) -> bool {
    bytes.len() > 32 && &bytes[..4] == b"DXBC" && u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]) as usize == bytes.len()
}

/// The file `parts` are kept in, when shaders are kept.
pub(super) fn shader_file(parts: &[&[u8]]) -> Option<PathBuf> {
    Some(SHADERS.get()?.join(alloc::format!("{}.dxbc", key(parts))))
}

/// How long a shader waits for its file: compiling it takes some 20 ms, and a file that somebody looks at (an antivirus) may take a minute.
const WITHIN: core::time::Duration = core::time::Duration::from_millis(500);

/// What `job` comes to, if it is over [`WITHIN`]; done on one thread kept for it. Once one is not, nothing more is asked of the folder by this
/// process until it is (batch 1323: one file held, and the window did not open). As `orbiters_core::at_hand`, which this crate does not know.
fn within<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc::{channel, Sender};
    type Job = Box<dyn FnOnce() + Send>;
    static JOBS: OnceLock<Option<Mutex<Sender<Job>>>> = OnceLock::new();
    static GIVEN: AtomicU64 = AtomicU64::new(0);
    static OVER: AtomicU64 = AtomicU64::new(0);
    static LEFT: AtomicU64 = AtomicU64::new(0);
    let jobs = JOBS.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        std::thread::Builder::new().name("kept-shaders".into()).spawn(move || rx.into_iter().for_each(|job| job())).ok().map(|_| Mutex::new(tx))
    });
    let (tx, rx) = channel();
    let id = {
        let jobs = jobs.as_ref()?.lock().unwrap_or_else(|p| p.into_inner());
        if LEFT.load(Ordering::Acquire) > OVER.load(Ordering::Acquire) {
            return None;
        }
        let id = GIVEN.fetch_add(1, Ordering::AcqRel) + 1;
        let job = move || {
            let _ = tx.send(job());
            OVER.store(id, Ordering::Release);
        };
        jobs.send(Box::new(job)).ok()?;
        id
    };
    let done = rx.recv_timeout(WITHIN).ok();
    if done.is_none() {
        LEFT.fetch_max(id, Ordering::AcqRel);
    }
    done
}

/// What was kept in `file`, if it is whole.
pub(super) fn kept_shader(file: &std::path::Path) -> Option<Vec<u8>> {
    let file = file.to_path_buf();
    let bytes = within(move || std::fs::read(file).ok()).flatten()?;
    whole(&bytes).then_some(bytes)
}

/// Keeps `bytes` in `file` (written beside it, then renamed: a reader never sees half of one). The folder keeps the 256
/// files used last.
pub(super) fn keep_shader(file: &std::path::Path, bytes: &[u8]) {
    if !whole(bytes) {
        return;
    }
    let (file, bytes) = (file.to_path_buf(), bytes.to_vec());
    within(move || keep_in(&file, &bytes));
}

fn keep_in(file: &std::path::Path, bytes: &[u8]) {
    let Some(dir) = file.parent() else { return };
    let _ = std::fs::create_dir_all(dir);
    let temp = file.with_extension(alloc::format!("{}.tmp", std::process::id()));
    if std::fs::write(&temp, bytes).is_err() || std::fs::rename(&temp, file).is_err() {
        let _ = std::fs::remove_file(&temp);
        return;
    }
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "dxbc"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    if files.len() > 256 {
        files.sort();
        for (_, old) in &files[..files.len() - 256] {
            let _ = std::fs::remove_file(old);
        }
    }
}

/// A kept shader read back is marked used (its time), so that the folder keeps what is in use.
pub(super) fn touch(file: &std::path::Path) {
    let file = file.to_path_buf();
    within(move || {
        if let Ok(f) = std::fs::File::options().write(true).open(file) {
            let _ = f.set_modified(std::time::SystemTime::now());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_differ_by_every_part_and_by_where_parts_split() {
        let a = key(&[b"float4 main()", b"vs_main", b"vs_5_1", &1u32.to_le_bytes()]);
        assert_eq!(a, key(&[b"float4 main()", b"vs_main", b"vs_5_1", &1u32.to_le_bytes()]));
        assert_ne!(a, key(&[b"float4 main()", b"vs_main", b"vs_5_1", &0u32.to_le_bytes()]));
        assert_ne!(a, key(&[b"float4 main()", b"fs_main", b"vs_5_1", &1u32.to_le_bytes()]));
        assert_ne!(key(&[b"ab", b"c"]), key(&[b"a", b"bc"]));
        assert_eq!(a.len(), 32);
    }

    #[test]
    fn only_a_whole_container_is_kept_or_read() {
        let mut dxbc = vec![0u8; 64];
        dxbc[..4].copy_from_slice(b"DXBC");
        dxbc[24..28].copy_from_slice(&64u32.to_le_bytes());
        assert!(whole(&dxbc));
        assert!(!whole(&dxbc[..63]), "cut short");
        let mut other = dxbc.clone();
        other[0] = b'X';
        assert!(!whole(&other));
    }
}
