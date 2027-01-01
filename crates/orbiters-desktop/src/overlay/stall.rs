//! Inspect a stuck overlay from outside its render thread. A successful OpenVR call is
//! acceptance of a texture, not proof it reached the display.
use orbiters_core::frame_progress::{self, Work};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

#[derive(Default)]
struct Progress {
    counts: (u64, u64),
    waiting: Option<Instant>,
    reported: bool,
}

impl Progress {
    fn stalled(&mut self, now: Instant, counts: (u64, u64), pending: bool) -> bool {
        let (accepted, refused) = std::mem::replace(&mut self.counts, counts);
        if counts.0 != accepted || (!pending && counts.1 == refused) {
            self.waiting = None;
            self.reported = false;
        }
        if !pending && counts.1 == refused {
            return false;
        }
        let since = *self.waiting.get_or_insert(now);
        if self.reported || now.duration_since(since) <= Duration::from_secs(1) {
            return false;
        }
        self.reported = true;
        true
    }
}

pub(super) struct Watch(Arc<AtomicU64>);

/// The loop's thread, and when its last turn began, in ms of [`since_start`].
static LOOP: AtomicU32 = AtomicU32::new(0);
static TURNED: AtomicU64 = AtomicU64::new(0);

fn since_start() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

impl Watch {
    pub(super) fn turn(&self) {
        self.0.fetch_add(1, Relaxed);
        TURNED.store(since_start(), Relaxed);
    }
}

/// The app quits and the loop has not come to its end: where it stands, in the log and the reports (60027, 60053 said "its own thread held", and
/// not by what). Read later with the release's symbols.
fn say_where() {
    let thread = LOOP.load(Relaxed);
    if thread == 0 {
        return;
    }
    let still = since_start().saturating_sub(TURNED.load(Relaxed));
    let step = orbiters_core::app_log::Word(super::orbit::block::step_now());
    orbiters_core::log_warn!("quitting: the overlay's loop stands still for {still} ms in \"{step}\": {at}", still = still, step = step, at = stack::Calls::of(thread)); // i18n: not shown (the log)
}

/// The desktop's panels' loop stands: where, in the log and the reports.
fn say_where_panels() {
    let thread = LOOP.load(Relaxed);
    if thread != 0 {
        let still = since_start().saturating_sub(TURNED.load(Relaxed));
        orbiters_core::log_warn!("the desktop panels' loop stands still for {still} ms: {at}", still = still, at = stack::Calls::of(thread)); // i18n: not shown (the log)
    }
}

/// How many looks, a second apart, see the desktop's panels' loop in one and the same turn before their process ends. A turn there is of
/// milliseconds, some hundred while windows are made; a driver that starts anew takes a few seconds.
const PANELS_STAND: u32 = 20;

/// Watches the loop of the panels beside VRChat's window, which is this thread. One that stands still never came back (60141: VRChat had been closed
/// for 163 s, at which its process leaves by itself, and it was still there at Quit): it says where it stands and ends, and the service starts
/// another while the panels are wanted.
pub(super) fn watch_panels() -> Watch {
    let turns = Arc::new(AtomicU64::new(0));
    let watch = Watch(turns.clone());
    // (A test's loop shares its process with the other tests.)
    if cfg!(test) {
        return watch;
    }
    // SAFETY: returns this thread's id, no handle.
    LOOP.store(unsafe { windows::Win32::System::Threading::GetCurrentThreadId() }, Relaxed);
    TURNED.store(since_start(), Relaxed);
    crate::ipc::when_held_say(say_where_panels);
    let _ = std::thread::Builder::new().name("panels-watch".into()).spawn(move || {
        let (mut last, mut looks) = (0, 0);
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let turn = turns.load(Relaxed);
            if turn == u64::MAX {
                break;
            }
            looks = if turn != 0 && turn == last { looks + 1 } else { 0 };
            last = turn;
            if looks >= PANELS_STAND {
                say_where_panels();
                orbiters_core::app_log::flush(Duration::from_millis(500));
                crate::ipc::end_here(1);
            }
        }
    });
    watch
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.0.store(u64::MAX, Relaxed);
    }
}

pub(super) fn watch() -> Watch {
    let turns = Arc::new(AtomicU64::new(0));
    let watch = Watch(turns.clone());
    // SAFETY: returns the id of this (render) thread without taking a handle.
    let render = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
    LOOP.store(render, Relaxed);
    TURNED.store(since_start(), Relaxed);
    crate::ipc::when_held_say(say_where);
    // Never join a diagnostic worker that could itself be waiting for the graphics driver.
    let _ = std::thread::Builder::new().name("overlay-watch".into()).spawn(move || {
        let mut progress = Progress::default();
        let mut last = 0;
        // Whether this pause's place was written.
        let mut placed = false;
        loop {
            // Four looks a second find a stall of a second as well as ten did (batch 1230 idle: six fewer wake-ups a second).
            std::thread::sleep(Duration::from_millis(250));
            let turn = turns.load(Relaxed);
            if turn == u64::MAX {
                break;
            }
            // A capture or GPU wait can also strand the renderer before the submission.
            // An idle overlay still turns but need not submit a texture.
            let stuck = turn != 0 && turn == last;
            last = turn;
            // Seen twice in the same turn: 250 to 500 ms in it. Where it stands is written now, whether or not it goes on after.
            if !stuck {
                placed = false;
            } else if !std::mem::replace(&mut placed, true) {
                crate::vr_log::append("overlay-exits.log", Some(crate::vr_log::ROTATE_AT), format!("{} pid={} the loop stands still in \"{}\" at {}\n", orbiters_core::now_utc_iso(), std::process::id(), super::orbit::block::step_now(), stack::of(render))); // i18n: not shown (local exit journal)
            }
            let pending = stuck || frame_progress::active().any(|(_, work)| matches!(work, Work::Submit | Work::Upload | Work::FrameSync));
            if progress.stalled(Instant::now(), frame_progress::counts(), pending) {
                report(progress.counts, render, stuck);
            }
        }
    });
    watch
}

fn report((accepted, refused): (u64, u64), render: u32, stuck: bool) {
    use crate::{perf, vr_log};
    let pid = std::process::id();
    let log = |s: String| vr_log::append("overlay-exits.log", Some(vr_log::ROTATE_AT), format!("{} pid={pid} {s}\n", orbiters_core::now_utc_iso())); // i18n: not shown (local exit journal)
    // Preserve the original stacks of work even if collecting GPU counters then blocks.
    let threads: Vec<_> = frame_progress::active().collect();
    log(format!("OpenVR no acceptance >1s accepted={accepted} refused={refused} render={render} stuck={stuck} threads={threads:?}")); // i18n: not shown (local exit journal)
    let mut gpu = perf::gpu::Gpu::open();
    let _ = gpu.as_mut().and_then(|gpu| gpu.sample());
    let before = perf::system_times();
    std::thread::sleep(Duration::from_millis(300));
    let cpu = before.zip(perf::system_times()).and_then(|((b, t), (busy, total))| (total > t).then(|| 100 * busy.saturating_sub(b) / (total - t)));
    let sample = gpu.as_mut().and_then(|gpu| gpu.sample());
    let system = sample.as_ref().map(|g| g.system.round());
    let overlay = sample.map(|g| g.of(&[pid]).0.round());
    log(format!("OpenVR load percent cpu={cpu:?} gpu={system:?} overlay_gpu={overlay:?} now={:?}", frame_progress::counts())); // i18n: not shown (local exit journal)
}

/// Where a thread of this process stands: its calls as `module+offset`, read with the release's own symbols afterwards. No names, no memory.
pub(crate) mod stack {
    /// Calls kept, the innermost first.
    const DEEP: usize = 40;

    #[cfg(target_arch = "x86_64")]
    fn calls(thread: u32) -> ([usize; DEEP], usize) {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Diagnostics::Debug::{GetThreadContext, RtlLookupFunctionEntry, RtlVirtualUnwind, CONTEXT, CONTEXT_FULL_AMD64, UNW_FLAG_NHANDLER};
        use windows::Win32::System::Threading::{GetCurrentProcessId, GetProcessIdOfThread, OpenThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION, THREAD_SUSPEND_RESUME};
        /// Windows wants a thread's registers on a 16 byte boundary.
        #[repr(align(16))]
        struct Registers(CONTEXT);
        let mut at = [0usize; DEEP];
        let mut n = 0;
        let mut registers = Registers(CONTEXT { ContextFlags: CONTEXT_FULL_AMD64, ..Default::default() });
        // SAFETY: the thread is one of ours, never this one; it is let go on before the handle closes. Nothing is allocated, locked or written while it is
        // held (it may hold the heap's lock): only its registers and its own stack are read, through the unwind tables of the modules loaded.
        unsafe {
            if thread == windows::Win32::System::Threading::GetCurrentThreadId() {
                return (at, 0);
            }
            let Ok(handle) = OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION, false, thread) else { return (at, 0) };
            // (A number is another program's once its thread ended.)
            if GetProcessIdOfThread(handle) == GetCurrentProcessId() && SuspendThread(handle) != u32::MAX {
                if GetThreadContext(handle, &mut registers.0).is_ok() {
                    let now = &mut registers.0;
                    while n < DEEP && now.Rip != 0 {
                        at[n] = now.Rip as usize;
                        n += 1;
                        let mut base = 0u64;
                        let entry = RtlLookupFunctionEntry(now.Rip, &mut base, None);
                        if entry.is_null() {
                            // A function that keeps no frame (or none of a module's): its caller is on top of the stack; further in, the chain is lost.
                            if n > 1 {
                                break;
                            }
                            now.Rip = *(now.Rsp as *const u64);
                            now.Rsp += 8;
                            continue;
                        }
                        let (mut data, mut frame) = (std::ptr::null_mut(), 0u64);
                        RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, now.Rip, entry, now, &mut data, &mut frame, None);
                    }
                }
                ResumeThread(handle);
            }
            let _ = CloseHandle(handle);
        }
        (at, n)
    }

    #[cfg(not(target_arch = "x86_64"))]
    fn calls(_thread: u32) -> ([usize; DEEP], usize) {
        ([0; DEEP], 0)
    }

    /// The module an address is in, by its file's name, and how far into it.
    fn named(address: usize) -> String {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::HMODULE;
        use windows::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT};
        let mut module = HMODULE::default();
        // SAFETY: an address looked up, never read; the module's count is left alone.
        let found = unsafe { GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, PCWSTR(address as *const u16), &mut module) };
        if found.is_err() {
            return "?".into();
        }
        let mut path = [0u16; 520];
        // SAFETY: a module just found, a buffer with its size.
        let n = unsafe { GetModuleFileNameW(Some(module), &mut path) } as usize;
        let path = String::from_utf16_lossy(&path[..n]);
        format!("{}+{:x}", path.rsplit('\\').next().unwrap_or_default(), address - module.0 as usize)
    }

    /// The programs a report names: Windows' own, SteamVR's, the graphics drivers' and ours. Any other (a program that puts itself into others) is
    /// one the person chose to run: "other", with no more of it.
    const NAMED: [&str; 28] = [
        "ntdll.dll", "kernelbase.dll", "kernel32.dll", "win32u.dll", "user32.dll", "gdi32full.dll", "combase.dll", "rpcrt4.dll", "ws2_32.dll", "mswsock.dll", "ucrtbase.dll",
        "vcruntime140.dll", "d3d11.dll", "d3d12.dll", "d3d12core.dll", "dxgi.dll", "dxcore.dll", "d3dcompiler_47.dll", "directxdatabasehelper.dll", "nvwgf2umx.dll", "nvldumdx.dll", "nvapi64.dll",
        "amdxx64.dll", "amdxc64.dll", "igd10iumd64.dll", "igd12umd64.dll", "vrclient_x64.dll", "openvr_api.dll",
    ];
    /// The module `name`, as a report names it: one of [`NAMED`], ours, or "other".
    fn module(name: &str, ours: Option<&str>) -> &'static str {
        let name = name.to_ascii_lowercase();
        if ours == Some(name.as_str()) {
            return "app"; // i18n: not shown (the log)
        }
        NAMED.iter().find(|n| **n == name).map_or("other", |n| n.trim_end_matches(".dll")) // i18n: not shown (the log)
    }

    /// How many modules the process `pid` has loaded so far, and the last of them: what a process waits in that has not come to its first line
    /// (a program that puts itself into others, an antivirus at a file of Windows').
    pub(crate) fn loaded_by(pid: u32) -> (usize, &'static str) {
        use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE};
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ};
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn K32EnumProcessModules(process: HANDLE, modules: *mut HMODULE, size: u32, needed: *mut u32) -> i32;
            fn K32GetModuleBaseNameW(process: HANDLE, module: HMODULE, name: *mut u16, size: u32) -> u32;
        }
        let ours = std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()));
        // SAFETY: a process opened to be read, closed at once; each list and its size are of this frame.
        unsafe {
            let Ok(process) = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) else { return (0, "not known") }; // i18n: not shown (the log)
            let (mut modules, mut needed, mut name) = ([HMODULE::default(); 512], 0u32, [0u16; 260]);
            let listed = K32EnumProcessModules(process, modules.as_mut_ptr(), size_of_val(&modules) as u32, &mut needed) != 0;
            let n = if listed { (needed as usize / size_of::<HMODULE>()).min(modules.len()) } else { 0 };
            let last = match n {
                0 => "not known", // i18n: not shown (the log)
                n => {
                    let len = K32GetModuleBaseNameW(process, modules[n - 1], name.as_mut_ptr(), name.len() as u32) as usize;
                    module(&String::from_utf16_lossy(&name[..len.min(name.len())]), ours.as_deref())
                }
            };
            let _ = CloseHandle(process);
            (n, last)
        }
    }

    /// Calls said in a report: past these it is the loop's own way in.
    const SAID: usize = 24;

    /// A thread's calls as a report may have them.
    pub(crate) struct Calls(String);

    impl Calls {
        pub(crate) fn of(thread: u32) -> Self {
            let ours = std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()));
            let (at, n) = calls(thread);
            Self(at[..n.min(SAID)].iter().map(|a| reported(&named(*a), ours.as_deref())).collect::<Vec<_>>().join(" "))
        }
    }

    fn reported(call: &str, ours: Option<&str>) -> String {
        let (module, offset) = call.rsplit_once('+').unwrap_or((call, ""));
        match self::module(module, ours) {
            "other" => "other".into(), // i18n: not shown (the log)
            known => format!("{known}+{offset}"),
        }
    }

    impl std::fmt::Display for Calls {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(&self.0)
        }
    }

    impl orbiters_core::app_log::Plain for Calls {
        fn plain(&self) -> String {
            self.0.clone()
        }
    }

    #[cfg(test)]
    #[test]
    fn a_report_names_no_program_of_the_persons() {
        let ours = Some("orbiters - n4n0.exe");
        assert_eq!(reported("NTDLL.DLL+9d4a4", ours), "ntdll+9d4a4");
        assert_eq!(reported("Orbiters - N4N0.exe+1a2b", ours), "app+1a2b");
        assert_eq!(reported("SomebodysOverlay64.dll+77", ours), "other");
        assert_eq!(reported("?", ours), "other");
    }

    pub(super) fn of(thread: u32) -> String {
        let (at, n) = calls(thread);
        at[..n].iter().map(|a| named(*a)).collect::<Vec<_>>().join(" ")
    }

    #[cfg(all(test, target_arch = "x86_64"))]
    #[test]
    fn a_thread_that_waits_is_found_where_it_waits_and_goes_on() {
        let (id, ids) = std::sync::mpsc::channel();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let waiting = std::thread::spawn(move || {
            // SAFETY: this thread's own number.
            id.send(unsafe { windows::Win32::System::Threading::GetCurrentThreadId() }).unwrap();
            wait.recv().is_ok()
        });
        let thread = ids.recv().unwrap();
        let ours = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().into_owned();
        let mut seen = String::new();
        // It may still be on its way to the wait.
        for _ in 0..200 {
            seen = of(thread);
            if seen.starts_with("ntdll.dll+") && seen.contains(&ours) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(seen.starts_with("ntdll.dll+") && seen.contains(&ours), "{seen}");
        go.send(()).unwrap();
        assert!(waiting.join().unwrap(), "let go on");
        // SAFETY: this thread's own number.
        assert_eq!(of(unsafe { windows::Win32::System::Threading::GetCurrentThreadId() }), "", "never itself");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blocked_submission_keeps_nested_work_on_the_right_thread() {
        // SAFETY: this test's calling thread.
        let tid = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
        let here = || frame_progress::active().filter(|(id, _)| *id == tid).map(|(_, work)| work).collect::<Vec<_>>();
        let result = frame_progress::submit(|| {
            let _capture = frame_progress::doing(Work::Capture);
            let map = frame_progress::doing(Work::GpuMap);
            let marks = here();
            assert!(marks.contains(&Work::Submit) && marks.contains(&Work::Capture) && marks.contains(&Work::GpuMap));
            drop(map);
            assert!(!here().contains(&Work::GpuMap));
            Err(())
        });
        assert_eq!(result, Err(()));
        assert!(here().is_empty());
    }

    #[test]
    fn idle_is_quiet_and_one_submission_reports_once_until_recovery() {
        let mut p = Progress::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        assert!(!p.stalled(at(0), (0, 0), false));
        assert!(!p.stalled(at(3000), (0, 0), true));
        assert!(!p.stalled(at(4000), (0, 0), true));
        assert!(p.stalled(at(4100), (0, 0), true));
        assert!(!p.stalled(at(6000), (0, 0), true));
        assert!(!p.stalled(at(6100), (1, 0), true));
        assert!(p.stalled(at(7200), (1, 0), true));
    }

    #[test]
    fn continuing_refusals_count_but_a_single_error_and_idle_do_not() {
        let mut p = Progress::default();
        let start = Instant::now();
        assert!(!p.stalled(start, (0, 1), false));
        assert!(!p.stalled(start + Duration::from_secs(2), (0, 1), false));
        assert!(!p.stalled(start + Duration::from_secs(3), (0, 2), false));
        assert!(p.stalled(start + Duration::from_secs(5), (0, 19), false));
        assert!(!p.stalled(start + Duration::from_secs(6), (1, 20), false));
    }
}
