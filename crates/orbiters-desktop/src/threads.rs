//! This process' threads as the system counts them, for the idle counts and the stand-in bench (`layers`: below both).

use std::collections::BTreeMap;

/// Lowers this thread's priority: what it does (reading text, drawing cards) must never take time from VRChat.
pub(crate) fn lower_priority() {
    #[cfg(windows)]
    // SAFETY: the calling thread's own pseudo handle.
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
    #[cfg(target_os = "macos")]
    // Below an app's ordinary work, but not "utility": macOS keeps that to the slow cores once the others are busy, and a look then took 8 to 11 s instead of half a one.
    // SAFETY: a plain call for the calling thread.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_DEFAULT, -10);
    }
}

/// A thread of this process: its name, how often it was switched to, its processor time (100 ns units).
pub(crate) struct Thread {
    pub(crate) name: String,
    pub(crate) switches: u64,
    pub(crate) cpu: u64,
    /// What it waits for now (Windows' `KWAIT_REASON`), when it waits.
    pub(crate) waits: Option<u32>,
}

#[cfg(windows)]
pub(crate) fn this_thread() -> u32 {
    // SAFETY: a plain call.
    unsafe { windows::Win32::System::Threading::GetCurrentThreadId() }
}

/// This process' threads by their number, from the one system call Task Manager makes too.
#[cfg(windows)]
pub(crate) fn threads() -> BTreeMap<u32, Thread> {
    use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation};
    // SYSTEM_PROCESS_INFORMATION's fixed part is 256 bytes on 64-bit Windows; its SYSTEM_THREAD_INFORMATIONs follow, 80 bytes each.
    const PROCESS: usize = 256;
    const THREAD: usize = 80;
    /// `KTHREAD_STATE`.
    const WAITING: u32 = 5;
    let mut buffer = vec![0u64; 512 * 1024];
    for _ in 0..4 {
        let mut needed = 0u32;
        // SAFETY: the buffer is as large as said, and aligned for the system's own structures.
        let status = unsafe { NtQuerySystemInformation(SystemProcessInformation, buffer.as_mut_ptr().cast(), (buffer.len() * 8) as u32, &mut needed) };
        if !status.is_ok() {
            buffer = vec![0u64; (needed as usize / 8).max(buffer.len()) + 16 * 1024];
            continue;
        }
        // SAFETY: the same memory as bytes.
        let bytes = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), buffer.len() * 8) };
        let u32_at = |at: usize| u32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap());
        let u64_at = |at: usize| u64::from_ne_bytes(bytes[at..at + 8].try_into().unwrap());
        let mut at = 0;
        loop {
            if u64_at(at + 80) as u32 == std::process::id() {
                return (0..u32_at(at + 4) as usize)
                    .map(|i| {
                        let t = at + PROCESS + i * THREAD;
                        let id = u64_at(t + 48) as u32;
                        (id, Thread { name: name_of(id), switches: u32_at(t + 64) as u64, cpu: u64_at(t) + u64_at(t + 8), waits: (u32_at(t + 68) == WAITING).then(|| u32_at(t + 72)) })
                    })
                    .collect();
            }
            let next = u32_at(at) as usize;
            if next == 0 {
                break;
            }
            at += next;
        }
        break;
    }
    BTreeMap::new()
}

#[cfg(windows)]
fn name_of(id: u32) -> String {
    use windows::Win32::Foundation::{CloseHandle, LocalFree, HLOCAL};
    use windows::Win32::System::Threading::{GetThreadDescription, OpenThread, THREAD_QUERY_LIMITED_INFORMATION};
    // SAFETY: a handle opened and closed here; the text is the system's, freed as it asks.
    unsafe {
        let Ok(thread) = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, id) else { return String::new() };
        let name = GetThreadDescription(thread)
            .map(|text| {
                let name = text.to_string().unwrap_or_default();
                let _ = LocalFree(Some(HLOCAL(text.0.cast())));
                name
            })
            .unwrap_or_default();
        let _ = CloseHandle(thread);
        name
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn this_thread() -> u32 {
    std::fs::read_link("/proc/thread-self").ok().and_then(|p| p.file_name()?.to_str()?.parse().ok()).unwrap_or(0)
}

#[cfg(target_os = "linux")]
pub(crate) fn threads() -> BTreeMap<u32, Thread> {
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir("/proc/self/task").into_iter().flatten().flatten() {
        let Some(id) = entry.file_name().to_str().and_then(|n| n.parse().ok()) else { continue };
        let name = std::fs::read_to_string(entry.path().join("comm")).unwrap_or_default().trim().to_string();
        let status = std::fs::read_to_string(entry.path().join("status")).unwrap_or_default();
        let switches = status.lines().filter_map(|l| l.strip_prefix("voluntary_ctxt_switches:")).find_map(|n| n.trim().parse().ok()).unwrap_or(0);
        out.insert(id, Thread { name, switches, cpu: 0, waits: None });
    }
    out
}

/// Not counted on a Mac (its kernel gives no per-thread count of switches): only the publishes are.
#[cfg(target_os = "macos")]
pub(crate) fn this_thread() -> u32 {
    0
}

#[cfg(target_os = "macos")]
pub(crate) fn threads() -> BTreeMap<u32, Thread> {
    BTreeMap::new()
}
