//! The processes of a Windows computer, by the one list Windows gives of all of them: their names, parents, times and counters come with
//! it, and none of them is opened. Asked for more (its file, its command line), one process alone is, with the least right there is
//! ([`PROCESS_QUERY_LIMITED_INFORMATION`]: never one to read its memory).
//!
//! `sysinfo` opens every process on the computer to list them, and asks each for the right to read its memory: beside a game with an
//! anti-cheat that is what a cheat does. Nothing of ours lists the processes with it on Windows (`tests::nothing_of_ours_opens_them_all`).
use std::path::PathBuf;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, LocalFree, FILETIME, HANDLE, HLOCAL};
use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, TerminateProcess, PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE};

/// A process as Windows lists it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Process {
    pub pid: u32,
    /// The process that started it (it may have ended since, and its number been given to another).
    pub parent: u32,
    /// Its program's file name.
    pub name: String,
    /// When it started, 100 ns units since 1601: with its number, that is which process it is.
    pub created: i64,
    /// User and kernel time, 100 ns units.
    pub cpu: u64,
    pub working: u64,
    /// The working set's pages of its own (Task Manager's "Memory"): what the process takes from the computer's RAM.
    pub private_working: u64,
    pub private: u64,
    pub read: u64,
    pub write: u64,
    pub threads: u32,
    pub priority: i32,
}

impl Process {
    pub fn is(&self, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name)
    }

    /// When it started, in Unix seconds.
    pub fn started_s(&self) -> u64 {
        (self.created / 10_000_000 - 11_644_473_600).max(0) as u64
    }
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: i32, into: *mut core::ffi::c_void, length: u32, needed: *mut u32) -> i32;
}

/// Every process now. The buffer Windows fills is made for the call and given back after it (batch 1237: kept, it was 1 MB of the
/// service at rest): never zeroed, only what Windows writes of it is ever memory. Its size is kept, so that one call does.
pub fn all() -> Vec<Process> {
    const PROCESSES: i32 = 5;
    // SYSTEM_PROCESS_INFORMATION, 64-bit Windows, as far as the I/O counters.
    #[repr(C)]
    struct Info {
        next: u32,
        threads: u32,
        private_working: i64,
        _hard_faults: u32,
        _threads_peak: u32,
        _cycles: u64,
        created: i64,
        user: i64,
        kernel: i64,
        name_bytes: u16,
        _name_max: u16,
        name: *const u16,
        priority: i32,
        pid: usize,
        parent: usize,
        _handles: u32,
        _session: u32,
        _key: usize,
        _peak_virtual: usize,
        _virtual: usize,
        _page_faults: u32,
        _peak_working: usize,
        working: usize,
        _quota: [usize; 4],
        _pagefile: usize,
        _peak_pagefile: usize,
        private: usize,
        _read_ops: i64,
        _write_ops: i64,
        _other_ops: i64,
        read: i64,
        write: i64,
    }
    static WORDS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(128 * 1024);
    for _ in 0..4 {
        let mut needed = 0u32;
        let words = WORDS.load(std::sync::atomic::Ordering::Relaxed);
        let mut buffer = Vec::<u64>::with_capacity(words);
        // SAFETY: the buffer has room for as much as said, and is aligned for the system's own structures.
        let status = unsafe { NtQuerySystemInformation(PROCESSES, buffer.as_mut_ptr().cast(), (words * 8) as u32, &mut needed) };
        if status >= 0 {
            let mut out = Vec::with_capacity(512);
            let base = buffer.as_ptr().cast::<u8>();
            let mut at = 0usize;
            loop {
                // SAFETY: each entry's offset comes from the one before, within what the system filled.
                let info = unsafe { &*base.add(at).cast::<Info>() };
                let name = if info.name.is_null() || info.name_bytes == 0 {
                    String::new()
                } else {
                    // SAFETY: the system's own text, of the length it says, inside the buffer.
                    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(info.name, info.name_bytes as usize / 2) })
                };
                out.push(Process {
                    pid: info.pid as u32,
                    parent: info.parent as u32,
                    name,
                    created: info.created,
                    cpu: (info.user + info.kernel).max(0) as u64,
                    working: info.working as u64,
                    private_working: info.private_working.max(0) as u64,
                    private: info.private as u64,
                    read: info.read.max(0) as u64,
                    write: info.write.max(0) as u64,
                    threads: info.threads,
                    priority: info.priority,
                });
                if info.next == 0 {
                    return out;
                }
                at += info.next as usize;
            }
        }
        WORDS.store((needed as usize / 8).max(words) + 16 * 1024, std::sync::atomic::Ordering::Relaxed);
    }
    Vec::new()
}

/// Those whose program has one of these names.
pub fn named(names: &[&str]) -> Vec<Process> {
    let mut all = all();
    all.retain(|p| names.iter().any(|n| p.is(n)));
    all
}

/// Whether a program of one of these names runs, for anyone on this computer.
pub fn runs(names: &[&str]) -> bool {
    !named(names).is_empty()
}

/// The process `pid`, while it runs.
pub fn one(pid: u32) -> Option<Process> {
    all().into_iter().find(|p| p.pid == pid && pid != 0)
}

/// `pid` and every process under it among `all`, by parent, each started no earlier than its parent (a number given again to a later
/// process is no child). Nothing when `pid` is not among them.
pub fn tree(all: &[Process], pid: u32) -> Vec<&Process> {
    let mut found: Vec<&Process> = all.iter().find(|p| p.pid == pid).into_iter().collect();
    let mut i = 0;
    while let Some(parent) = found.get(i).copied() {
        for child in all.iter().filter(|c| c.parent == parent.pid && c.created >= parent.created) {
            if !found.iter().any(|f| f.pid == child.pid) {
                found.push(child);
            }
        }
        i += 1;
    }
    found
}

/// One process, opened; closed when dropped.
struct Opened(HANDLE);
impl Opened {
    fn new(pid: u32, rights: PROCESS_ACCESS_RIGHTS) -> Option<Self> {
        // SAFETY: a handle of ours alone, closed in `drop`.
        (pid != 0).then(|| unsafe { OpenProcess(rights, false, pid) }.ok().map(Self)).flatten()
    }
}
impl Drop for Opened {
    fn drop(&mut self) {
        // SAFETY: opened in `new`.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The program's file of `pid` (none where Windows does not say: another account's, or one that is gone).
pub fn file_of(pid: u32) -> Option<PathBuf> {
    let process = Opened::new(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let mut buffer = vec![0u16; 32_768];
    let mut size = buffer.len() as u32;
    // SAFETY: a buffer of ours, of the size said.
    unsafe { QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut size) }.ok()?;
    Some(PathBuf::from(String::from_utf16_lossy(&buffer[..size as usize])))
}

/// The command line of `pid`, its program first; empty where Windows does not say.
pub fn arguments(pid: u32) -> Vec<String> {
    crate::launcher_seen::command_line(pid).map(|line| split(&line)).unwrap_or_default()
}

/// A command line taken apart as Windows' own programs do it.
pub fn split(line: &str) -> Vec<String> {
    #[link(name = "shell32")]
    extern "system" {
        fn CommandLineToArgvW(line: *const u16, count: *mut i32) -> *mut *mut u16;
    }
    // (Of an empty line it would make this program's own.)
    if line.trim().is_empty() {
        return Vec::new();
    }
    let wide: Vec<u16> = line.encode_utf16().chain([0]).collect();
    let mut count = 0;
    // SAFETY: a text of ours with its end; what Windows makes of it is that many texts, each with its end, let go of here in one piece.
    unsafe {
        let words = CommandLineToArgvW(wide.as_ptr(), &mut count);
        if words.is_null() {
            return Vec::new();
        }
        let out = (0..count.max(0) as usize).map(|i| PWSTR(*words.add(i)).to_string().unwrap_or_default()).collect();
        let _ = LocalFree(Some(HLOCAL(words.cast())));
        out
    }
}

/// Ends the very process that `pid` was when it was listed (`created`): not another one Windows has given its number to since.
pub fn end(pid: u32, created: i64) -> bool {
    let Some(process) = Opened::new(pid, PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION) else { return false };
    let (mut born, mut exited, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: out-parameters on the stack, and a process opened for this.
    unsafe {
        let known = GetProcessTimes(process.0, &mut born, &mut exited, &mut kernel, &mut user).is_ok();
        let born = ((born.dwHighDateTime as i64) << 32) | born.dwLowDateTime as i64;
        known && born == created && TerminateProcess(process.0, 1).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This test, and one it starts: found by name, parent and start; its file and command line asked of it alone; ended as itself only.
    #[test]
    fn a_process_is_listed_asked_and_ended() {
        let mut child = std::process::Command::new("ping.exe").args(["-n", "60", "127.0.0.1", "-w", "90"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let all = all();
        let me = all.iter().find(|p| p.pid == std::process::id()).expect("this test");
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        assert!(me.started_s() <= now + 1 && me.started_s() + 24 * 3600 > now, "{} {now}", me.started_s());
        assert_eq!(file_of(me.pid).unwrap().canonicalize().unwrap(), std::env::current_exe().unwrap().canonicalize().unwrap());
        assert_eq!(arguments(me.pid)[1..], std::env::args().collect::<Vec<_>>()[1..]);
        let ping = all.iter().find(|p| p.pid == child.id()).expect("what it started");
        assert!(ping.is("PING.exe") && ping.parent == me.pid && ping.created >= me.created);
        assert_eq!(arguments(ping.pid)[1..], ["-n", "60", "127.0.0.1", "-w", "90"]);
        assert!(tree(&all, me.pid).iter().any(|p| p.pid == ping.pid));
        assert!(named(&["ping.EXE"]).iter().any(|p| p.pid == ping.pid) && runs(&["nothing", "ping.exe"]));
        assert!(!end(ping.pid, ping.created + 1), "another process of that number");
        assert!(child.try_wait().unwrap().is_none());
        assert!(end(ping.pid, ping.created));
        child.wait().unwrap();
        assert!(file_of(0).is_none() && one(0).is_none() && arguments(u32::MAX - 1).is_empty());
    }

    #[test]
    fn a_tree_is_by_parent_and_by_time() {
        let p = |pid, parent, created| Process { pid, parent, created, ..Default::default() };
        // 30 has a parent's number that was given again; 40 and 41 name each other.
        let all = [p(1, 0, 5), p(10, 1, 10), p(20, 10, 11), p(21, 20, 12), p(30, 10, 3), p(40, 41, 1), p(41, 40, 1)];
        let of = |pid| tree(&all, pid).iter().map(|p| p.pid).collect::<Vec<_>>();
        assert_eq!(of(10), [10, 20, 21]);
        assert_eq!(of(40), [40, 41]);
        assert!(of(99).is_empty());
    }

    #[test]
    fn a_command_line_is_taken_apart_as_windows_does() {
        for (line, words) in [
            (r#""C:\Program Files\Unity\Unity.exe" -projectpath "H:\Unity projects\N4N0 sample" -useHub"#, vec![r"C:\Program Files\Unity\Unity.exe", "-projectpath", r"H:\Unity projects\N4N0 sample", "-useHub"]),
            (r"C:\a\b.exe  x	y ", vec![r"C:\a\b.exe", "x", "y"]),
            (r#"a.exe "D:\end\\" "a\"b" c\d "" pre"mid dle"post"#, vec!["a.exe", r"D:\end\", "a\"b", r"c\d", "", "premid dlepost"]),
            ("  ", vec![]),
        ] {
            assert_eq!(split(line), words, "{line}");
        }
    }

    /// No source of ours lists the processes with `sysinfo` on Windows: it opens every one of them, a game too, with the right to read its
    /// memory. A line that is for a Mac or Linux alone, or that no person's computer runs, says so at its end.
    #[test]
    fn nothing_of_ours_opens_them_all() {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let (mut folders, mut found, mut read) = (vec![crates.to_path_buf()], vec![], 0);
        while let Some(folder) = folders.pop() {
            for at in std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.path()) {
                if at.is_dir() {
                    if !at.ends_with("target") {
                        folders.push(at);
                    }
                } else if at.extension().is_some_and(|e| e == "rs") && !at.ends_with("win_process.rs") {
                    read += 1;
                    for (n, line) in std::fs::read_to_string(&at).unwrap_or_default().lines().enumerate() {
                        let lists = line.contains("ProcessesToUpdate::All") || line.contains("new_all()") || line.contains("refresh_all()");
                        if lists && !["// not on Windows", "// tests only"].iter().any(|w| line.trim_end().ends_with(w)) {
                            found.push(format!("{}:{}", at.strip_prefix(crates).unwrap().display(), n + 1));
                        }
                    }
                }
            }
        }
        assert!(read > 500, "{read}");
        assert!(found.is_empty(), "{found:#?}");
    }
}
