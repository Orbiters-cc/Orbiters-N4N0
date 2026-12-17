//! Private WebView2 profile lifetime and lightweight Rust session guard (LF-10).
//!
//! Replaces the hidden PowerShell + WMI polling watcher (`~63 MB` private RAM, `200–400 ms` .NET
//! start, `100 ms` polling + `Get-CimInstance Win32_Process`) with an independent child process of
//! our own binary (`--web-guard <root> <folder> <pid>`). While idle, the guard blocks synchronously
//! in `WaitForMultipleObjects(INFINITE)` on the owner's process handle and a directory change handle
//! on `<folder>` (0.0% idle CPU, ~2 MB private RAM). On owner exit or `done` marker creation, it
//! finds only `msedgewebview2.exe` processes matching `--user-data-dir=<folder>` via Toolhelp32 +
//! `NtQueryInformationProcess(ProcessCommandLineInformation)`, terminates them, verifies no reparse
//! points exist, and removes the profile directory cleanly.

use std::{
    collections::HashSet,
    ffi::OsStr,
    fs::OpenOptions,
    io::ErrorKind,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::{MetadataExt, OpenOptionsExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant, SystemTime},
};

use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{
            CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_EVENT, WAIT_OBJECT_0,
        },
        Storage::FileSystem::{
            FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification,
            GetFullPathNameW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_NOTIFY_CHANGE_FILE_NAME,
        },
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                TH32CS_SNAPPROCESS,
            },
            Threading::{
                OpenProcess, TerminateProcess, WaitForMultipleObjects, WaitForSingleObject,
                INFINITE, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
                PROCESS_TERMINATE,
            },
        },
    },
};

/// Subcommand argument handled by the host executable (`orbiters-desktop.exe --web-guard <root> <folder> <pid>`).
pub const GUARD_ARG: &str = "--web-guard";

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
const PROFILE_ROOT_NAME: &str = "Orbiters-QR-Web-owned-v1";

/// Set by hosts whose `main()` handles [`GUARD_ARG`] (such as `orbiters-desktop.exe` and examples).
static SELF_GUARD: AtomicBool = AtomicBool::new(false);

/// Tells `orbiters-web` that the current executable handles [`GUARD_ARG`] in `main()`.
pub fn enable_self_guard() {
    SELF_GUARD.store(true, Ordering::Relaxed);
}

/// If `args` begins with [`GUARD_ARG`], runs the profile guard and returns `Some(result)`.
/// Otherwise registers this executable as self-guard capable and returns `None`.
pub fn maybe_run_guard(args: &[String]) -> Option<anyhow::Result<()>> {
    if args.first().map(String::as_str) == Some(GUARD_ARG) {
        return Some(run_guard(&args[1..]));
    }
    enable_self_guard();
    None
}

/// Independent watcher survives host exit; retained directories are durable retry records.
pub struct Profile {
    pub path: PathBuf,
    lock: Option<std::fs::File>,
}

impl Profile {
    pub fn new(closed: &AtomicBool) -> anyhow::Result<Self> {
        let root = std::env::temp_dir().join(PROFILE_ROOT_NAME);
        std::fs::create_dir_all(&root)?;
        anyhow::ensure!(
            std::fs::symlink_metadata(&root)?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "profile root is redirected"
        );
        let path = tempfile::Builder::new().prefix("session-").tempdir_in(&root)?.keep();
        let mut guard = Self { path: path.clone(), lock: None };
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .share_mode(1)
            .open(path.join("owner.lock"))?;
        guard.lock = Some(lock);
        let mut child = spawn_guard(&root, &path, std::process::id())?;
        let start = Instant::now();
        while !path.join("ready").exists() {
            anyhow::ensure!(!closed.load(Ordering::Relaxed), "browser startup cancelled");
            anyhow::ensure!(
                child.try_wait()?.is_none() && start.elapsed() < Duration::from_secs(15),
                "profile watcher failed to start"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(guard)
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        self.lock.take();
        if !self.path.join("ready").exists() {
            // No browser is started until watcher readiness. Remove a failed bootstrap record.
            let _ = std::fs::remove_dir_all(&self.path);
            return;
        }
        let _ = std::fs::write(self.path.join("done"), b"");
        let start = Instant::now();
        while self.path.exists() && start.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(15));
        }
    }
}

/// Resolves the guard executable and spawns it detached from any kill-on-close job object.
fn spawn_guard(root: &Path, owned: &Path, owner_pid: u32) -> anyhow::Result<Child> {
    let mut cmd = build_guard_command(root, owned, owner_pid)?;
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    match cmd.creation_flags(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB).spawn() {
        Ok(child) => Ok(child),
        // A job that refuses breakaway: start without breakaway (still no window).
        Err(e) if e.raw_os_error() == Some(5) => {
            cmd.creation_flags(CREATE_NO_WINDOW);
            Ok(cmd.spawn()?)
        }
        Err(e) => Err(e.into()),
    }
}

fn find_guard_exe() -> Option<PathBuf> {
    if let Some(override_exe) = std::env::var_os("ORBITERS_WEB_GUARD_EXE") {
        let p = PathBuf::from(override_exe);
        if p.is_file() {
            return Some(p);
        }
    }
    if SELF_GUARD.load(Ordering::Relaxed) {
        return std::env::current_exe().ok();
    }
    let exe = std::env::current_exe().ok()?;
    for dir in [exe.parent(), exe.parent().and_then(Path::parent)] {
        if let Some(dir) = dir {
            let candidate = dir.join("orbiters-web-guard.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn build_guard_command(root: &Path, owned: &Path, owner_pid: u32) -> anyhow::Result<Command> {
    if let Some(exe) = find_guard_exe() {
        let mut cmd = Command::new(exe);
        cmd.arg(GUARD_ARG).arg(root).arg(owned).arg(owner_pid.to_string());
        return Ok(cmd);
    }
    #[cfg(test)]
    {
        // Fallback for `cargo test -p orbiters-web --lib` when `orbiters-web-guard.exe` was not built.
        let exe = std::env::current_exe()?;
        let mut cmd = Command::new(exe);
        cmd.args(["--exact", "lifetime::tests::__web_guard_child_helper", "--ignored", "--nocapture"])
            .env("ORBITERS_WEB_GUARD_ROOT", root)
            .env("ORBITERS_WEB_GUARD_PATH", owned)
            .env("ORBITERS_WEB_GUARD_PID", owner_pid.to_string());
        return Ok(cmd);
    }
    #[cfg(not(test))]
    anyhow::bail!("profile guard executable unavailable (call orbiters_web::maybe_run_guard in main)");
}

/// Entry point for `--web-guard <root> <folder> <pid>`.
pub fn run_guard(args: &[String]) -> anyhow::Result<()> {
    anyhow::ensure!(args.len() == 3, "usage: {GUARD_ARG} <root> <folder> <pid>");
    let root = full_path(Path::new(&args[0]))?;
    anyhow::ensure!(
        !is_reparse_point(&root)?,
        "Linked profile root"
    );
    let owned = safe_folder(&root, Path::new(&args[1]))?;
    let owner_pid: u32 = args[2].parse().map_err(|_| anyhow::anyhow!("invalid owner pid"))?;
    anyhow::ensure!(owner_pid != 0, "invalid owner pid");

    let owner = OwnedHandle::open_process(PROCESS_SYNCHRONIZE, owner_pid)
        .ok_or_else(|| anyhow::anyhow!("owner process {owner_pid} unavailable"))?;

    let mut retry = HashSet::new();
    if let Ok(entries) = std::fs::read_dir(&root) {
        for entry in entries.flatten() {
            let p = entry.path();
            if paths_equal_ci(&p, &owned) {
                continue;
            }
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            if let Ok(full) = safe_folder(&root, &p) {
                match probe_lock(&full.join("owner.lock")) {
                    LockState::Free | LockState::Missing => {
                        retry.insert(full);
                    }
                    LockState::Held => {}
                }
            }
        }
    }

    // Ready first: cleaning older sessions is no reason for this page to wait (Request 18).
    std::fs::write(owned.join("ready"), b"")?;

    // Watch direct directory entries of `owned` for the `done` marker (no subtree polling).
    let dir_watch = DirChangeHandle::new(&owned)?;

    retry_cleanup(&root, &owned, &mut retry);

    let done = owned.join("done");
    while !done.exists() && !owner.is_signaled() {
        let timeout_ms = if retry.is_empty() { INFINITE } else { 250 };
        let handles = [owner.raw(), dir_watch.raw()];
        // SAFETY: both handles are valid waitable Win32 kernel handles kept alive for this call.
        let wait = unsafe { WaitForMultipleObjects(&handles, false, timeout_ms) };
        if wait == WAIT_OBJECT_0 {
            // Owner exited.
            break;
        }
        if wait == WAIT_EVENT(WAIT_OBJECT_0.0 + 1) {
            // Re-arm BEFORE checking `done.exists()` so a `done` write cannot be missed.
            if !dir_watch.next() {
                break;
            }
            if done.exists() {
                break;
            }
        }
        if !retry.is_empty() {
            retry_cleanup(&root, &owned, &mut retry);
        }
    }

    // Release our directory notification handle on `owned` before removing `owned`.
    drop(dir_watch);
    drop(owner);

    retry.insert(owned.clone());
    while !retry.is_empty() {
        retry_cleanup(&root, &owned, &mut retry);
        if !retry.is_empty() {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    Ok(())
}

/// RAII wrapper for a Win32 kernel `HANDLE` closed via `CloseHandle`.
struct OwnedHandle(HANDLE);

impl OwnedHandle {
    fn open_process(access: windows::Win32::System::Threading::PROCESS_ACCESS_RIGHTS, pid: u32) -> Option<Self> {
        // SAFETY: plain Win32 OpenProcess call; returned handle is owned and closed on Drop.
        let h = unsafe { OpenProcess(access, false, pid).ok()? };
        if h.is_invalid() {
            return None;
        }
        Some(Self(h))
    }

    fn raw(&self) -> HANDLE {
        self.0
    }

    fn is_signaled(&self) -> bool {
        // SAFETY: valid handle with SYNCHRONIZE access; zero timeout never blocks.
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 }
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: sole owner of the handle.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// RAII wrapper for `FindFirstChangeNotificationW` handle closed via `FindCloseChangeNotification`.
struct DirChangeHandle(HANDLE);

impl DirChangeHandle {
    fn new(dir: &Path) -> anyhow::Result<Self> {
        let w = wide_os(dir.as_os_str());
        // SAFETY: null-terminated UTF-16 path; handle closed on Drop.
        let h = unsafe { FindFirstChangeNotificationW(PCWSTR(w.as_ptr()), false, FILE_NOTIFY_CHANGE_FILE_NAME)? };
        anyhow::ensure!(h != INVALID_HANDLE_VALUE && !h.is_invalid(), "FindFirstChangeNotificationW failed");
        Ok(Self(h))
    }

    fn raw(&self) -> HANDLE {
        self.0
    }

    fn next(&self) -> bool {
        // SAFETY: valid change notification handle.
        unsafe { FindNextChangeNotification(self.0).is_ok() }
    }
}

impl Drop for DirChangeHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: sole owner of the change notification handle.
            unsafe {
                let _ = FindCloseChangeNotification(self.0);
            }
        }
    }
}

enum LockState {
    Free,
    Held,
    Missing,
}

fn probe_lock(record: &Path) -> LockState {
    match OpenOptions::new().read(true).write(true).share_mode(0).open(record) {
        Ok(file) => {
            drop(file);
            LockState::Free
        }
        Err(e) if e.kind() == ErrorKind::NotFound => LockState::Missing,
        Err(_) => LockState::Held,
    }
}

fn retry_cleanup(root: &Path, owned: &Path, retry: &mut HashSet<PathBuf>) {
    let snapshot: Vec<PathBuf> = retry.iter().cloned().collect();
    for p in snapshot {
        if !paths_equal_ci(&p, owned) && p.exists() {
            match probe_lock(&p.join("owner.lock")) {
                LockState::Free => {}
                LockState::Held => {
                    retry.remove(&p);
                    continue;
                }
                LockState::Missing => {
                    // Bootstrap orphan grace window (30 s): skip for now if newly created.
                    let recent = std::fs::symlink_metadata(&p)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|mtime| SystemTime::now().duration_since(mtime).ok())
                        .is_none_or(|age| age < Duration::from_secs(30));
                    if recent {
                        continue;
                    }
                }
            }
        }
        if !p.exists() {
            retry.remove(&p);
            continue;
        }
        if clean(root, &p).is_ok() {
            retry.remove(&p);
        }
    }
}

fn clean(root: &Path, p: &Path) -> anyhow::Result<()> {
    let full = safe_folder(root, p)?;
    terminate_matching_webviews(&full)?;
    ensure_no_reparse_descendants(&full)?;
    remove_tree_no_reparse(&full)?;
    Ok(())
}

/// Validates that `path` is a direct child of `root` matching `^session-[A-Za-z0-9]+$` and is not a reparse point.
pub(crate) fn safe_folder(root: &Path, path: &Path) -> anyhow::Result<PathBuf> {
    let root_full = full_path(root)?;
    anyhow::ensure!(!is_reparse_point(&root_full)?, "Linked profile root");
    let full = full_path(path)?;
    let parent = full.parent().ok_or_else(|| anyhow::anyhow!("Unowned profile"))?;
    let name = full.file_name().and_then(|n| n.to_str()).ok_or_else(|| anyhow::anyhow!("Unowned profile"))?;
    let valid_name = name
        .strip_prefix("session-")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric()));
    anyhow::ensure!(paths_equal_ci(parent, &root_full) && valid_name, "Unowned profile");
    anyhow::ensure!(!is_reparse_point(&full)?, "Linked profile");
    Ok(full)
}

fn wide_os(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}

/// Resolves `.` / `..` via Win32 `GetFullPathNameW` without following symlinks or junctions.
fn full_path(path: &Path) -> anyhow::Result<PathBuf> {
    let w = wide_os(path.as_os_str());
    let mut buf = vec![0u16; 260];
    loop {
        // SAFETY: `w` is null-terminated UTF-16 and `buf` has valid writable length.
        let n = unsafe { GetFullPathNameW(PCWSTR(w.as_ptr()), Some(&mut buf), None) } as usize;
        anyhow::ensure!(n != 0, "GetFullPathNameW failed for {}", path.display());
        if n < buf.len() {
            buf.truncate(n);
            break;
        }
        buf.resize(n + 1, 0);
    }
    // Strip trailing separator unless it is a drive root like `C:\`.
    while buf.len() > 3 && matches!(buf.last(), Some(b) if *b == b'\\' as u16 || *b == b'/' as u16) {
        buf.pop();
    }
    Ok(PathBuf::from(std::ffi::OsString::from_wide(&buf)))
}

fn paths_equal_ci(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

fn is_reparse_point(path: &Path) -> anyhow::Result<bool> {
    let meta = std::fs::symlink_metadata(path)?;
    Ok(meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0)
}

fn ensure_no_reparse_descendants(dir: &Path) -> anyhow::Result<()> {
    anyhow::ensure!(!is_reparse_point(dir)?, "Linked profile");
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        let meta = std::fs::symlink_metadata(&p)?;
        anyhow::ensure!(
            meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "Linked profile content"
        );
        if meta.is_dir() {
            ensure_no_reparse_descendants(&p)?;
        }
    }
    Ok(())
}

fn remove_tree_no_reparse(dir: &Path) -> anyhow::Result<()> {
    anyhow::ensure!(!is_reparse_point(dir)?, "Linked profile");
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        let meta = std::fs::symlink_metadata(&p)?;
        anyhow::ensure!(
            meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "Linked profile content"
        );
        if meta.is_dir() {
            remove_tree_no_reparse(&p)?;
        } else {
            remove_file_force(&p)?;
        }
    }
    remove_dir_force(dir)?;
    Ok(())
}

fn remove_file_force(p: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::PermissionDenied => {
            if let Ok(meta) = std::fs::symlink_metadata(p) {
                let mut perms = meta.permissions();
                if perms.readonly() {
                    perms.set_readonly(false);
                    let _ = std::fs::set_permissions(p, perms);
                    return std::fs::remove_file(p);
                }
            }
            Err(e)
        }
        Err(e) => Err(e),
    }
}

fn remove_dir_force(p: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir(p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::PermissionDenied => {
            if let Ok(meta) = std::fs::symlink_metadata(p) {
                let mut perms = meta.permissions();
                if perms.readonly() {
                    perms.set_readonly(false);
                    let _ = std::fs::set_permissions(p, perms);
                    return std::fs::remove_dir(p);
                }
            }
            Err(e)
        }
        Err(e) => Err(e),
    }
}

/// Matches `--user-data-dir="?<profile>(?:[\\"]|\s|$)` case-insensitively without regex overhead.
pub(crate) fn command_line_uses_profile(cmdline: &str, profile: &str) -> bool {
    let profile_low = profile.trim_end_matches(['\\', '/']).to_lowercase();
    if profile_low.is_empty() {
        return false;
    }
    let cmd_low = cmdline.to_lowercase();
    const FLAG: &str = "--user-data-dir=";
    let mut search = cmd_low.as_str();
    while let Some(pos) = search.find(FLAG) {
        let mut rest = &search[pos + FLAG.len()..];
        if let Some(unquoted) = rest.strip_prefix('"') {
            rest = unquoted;
        }
        if let Some(after) = rest.strip_prefix(profile_low.as_str()) {
            let boundary = after.is_empty()
                || after.starts_with('\\')
                || after.starts_with('/')
                || after.starts_with('"')
                || after.chars().next().is_some_and(char::is_whitespace);
            if boundary {
                return true;
            }
        }
        search = &search[pos + FLAG.len()..];
    }
    false
}

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *mut u16,
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQueryInformationProcess(
        process_handle: HANDLE,
        process_information_class: u32,
        process_information: *mut core::ffi::c_void,
        process_information_length: u32,
        return_length: *mut u32,
    ) -> i32;
}

/// Reads the command line of `pid` using `NtQueryInformationProcess(ProcessCommandLineInformation = 60)`
/// with only `PROCESS_QUERY_LIMITED_INFORMATION` (no WMI, no `ReadProcessMemory`).
fn query_command_line(pid: u32) -> Option<String> {
    const PROCESS_COMMAND_LINE_INFORMATION: u32 = 60;
    const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;
    const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;
    const STATUS_BUFFER_OVERFLOW: i32 = 0x8000_0005u32 as i32;

    let handle = OwnedHandle::open_process(PROCESS_QUERY_LIMITED_INFORMATION, pid)?;
    let mut buf = vec![0u64; 512]; // 4 KiB, 8-byte aligned
    for _ in 0..2 {
        let mut needed: u32 = 0;
        let cap = (buf.len() * std::mem::size_of::<u64>()) as u32;
        // SAFETY: `buf` is properly aligned and `cap` matches its byte length.
        let status = unsafe {
            NtQueryInformationProcess(
                handle.raw(),
                PROCESS_COMMAND_LINE_INFORMATION,
                buf.as_mut_ptr().cast(),
                cap,
                &mut needed,
            )
        };
        if status >= 0 {
            let byte_len = buf.len() * std::mem::size_of::<u64>();
            if byte_len < std::mem::size_of::<UnicodeString>() {
                return None;
            }
            // SAFETY: kernel wrote a valid `UNICODE_STRING` at the start of `buf`.
            let us = unsafe { &*buf.as_ptr().cast::<UnicodeString>() };
            if us.buffer.is_null() || us.length == 0 {
                return Some(String::new());
            }
            let base = buf.as_ptr() as usize;
            let end = base + byte_len;
            let ptr = us.buffer as usize;
            let len_bytes = us.length as usize;
            if ptr < base || ptr.checked_add(len_bytes).is_none_or(|e| e > end) || len_bytes % 2 != 0 {
                return None;
            }
            // SAFETY: verified `us.buffer..us.buffer+len_bytes` lies inside `buf` and is 2-byte aligned.
            let slice = unsafe { std::slice::from_raw_parts(us.buffer, len_bytes / 2) };
            return Some(String::from_utf16_lossy(slice));
        }
        if matches!(status, STATUS_INFO_LENGTH_MISMATCH | STATUS_BUFFER_TOO_SMALL | STATUS_BUFFER_OVERFLOW) && needed > 0 {
            buf.resize((needed as usize).div_ceil(std::mem::size_of::<u64>()) + 2, 0);
            continue;
        }
        return None;
    }
    None
}

/// Enumerates only `msedgewebview2.exe` processes via Toolhelp32 whose command line points at `profile`.
fn matching_webview_pids(profile: &Path) -> Vec<u32> {
    let profile_str = profile.to_string_lossy();
    // SAFETY: plain Toolhelp32 process snapshot, closed via `OwnedHandle`.
    let Ok(raw_snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return Vec::new();
    };
    if raw_snap.is_invalid() {
        return Vec::new();
    }
    let snap = OwnedHandle(raw_snap);
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut out = Vec::new();
    // SAFETY: `entry.dwSize` initialized; snapshot handle is valid.
    if unsafe { Process32FirstW(snap.raw(), &mut entry) }.is_ok() {
        loop {
            let nul = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..nul]);
            if name.eq_ignore_ascii_case("msedgewebview2.exe") {
                if let Some(cmd) = query_command_line(entry.th32ProcessID) {
                    if command_line_uses_profile(&cmd, &profile_str) {
                        out.push(entry.th32ProcessID);
                    }
                }
            }
            // SAFETY: continuing Toolhelp32 iteration on valid snapshot.
            if unsafe { Process32NextW(snap.raw(), &mut entry) }.is_err() {
                break;
            }
        }
    }
    out
}

fn terminate_matching_webviews(profile: &Path) -> anyhow::Result<()> {
    let pids = matching_webview_pids(profile);
    if pids.is_empty() {
        return Ok(());
    }
    let mut waiting = Vec::with_capacity(pids.len());
    for pid in pids {
        if let Some(h) = OwnedHandle::open_process(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, pid) {
            // SAFETY: handle opened with PROCESS_TERMINATE.
            if unsafe { TerminateProcess(h.raw(), 1) }.is_ok() {
                waiting.push(h);
            }
        }
    }
    for h in &waiting {
        // SAFETY: handle opened with PROCESS_SYNCHRONIZE.
        unsafe {
            let _ = WaitForSingleObject(h.raw(), 300);
        }
    }
    drop(waiting);
    if !matching_webview_pids(profile).is_empty() {
        anyhow::bail!("Browser exit pending");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::{
        Foundation::FILETIME,
        System::{
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
            Threading::GetProcessTimes,
        },
    };

    /// Helper test invoked as a child process when `cargo test -p orbiters-web --lib` runs without pre-built bins.
    #[test]
    #[ignore]
    fn __web_guard_child_helper() {
        let root = std::env::var("ORBITERS_WEB_GUARD_ROOT").expect("root env");
        let path = std::env::var("ORBITERS_WEB_GUARD_PATH").expect("path env");
        let pid = std::env::var("ORBITERS_WEB_GUARD_PID").expect("pid env");
        run_guard(&[root, path, pid]).expect("guard run");
    }

    fn filetime_to_100ns(ft: FILETIME) -> u64 {
        ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
    }

    fn process_cpu_100ns(child: &Child) -> u64 {
        let mut create = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        let h = HANDLE(child.as_raw_handle());
        unsafe {
            GetProcessTimes(h, &mut create, &mut exit, &mut kernel, &mut user).expect("GetProcessTimes");
        }
        filetime_to_100ns(kernel) + filetime_to_100ns(user)
    }

    fn process_private_bytes(child: &Child) -> usize {
        let mut pmc = PROCESS_MEMORY_COUNTERS_EX::default();
        let h = HANDLE(child.as_raw_handle());
        let ok = unsafe {
            K32GetProcessMemoryInfo(
                h,
                (&raw mut pmc).cast(),
                std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            )
        };
        assert!(ok.as_bool(), "K32GetProcessMemoryInfo");
        pmc.PrivateUsage
    }

    fn wait_until(timeout: Duration, pred: impl Fn() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if pred() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        pred()
    }

    #[test]
    fn command_line_matching_requires_exact_profile_boundary() {
        let p = r"C:\Temp\Orbiters-QR-Web-owned-v1\session-abc123";
        assert!(command_line_uses_profile(
            &format!(r#"msedgewebview2.exe --user-data-dir="{p}" --type=renderer"#),
            p
        ));
        assert!(command_line_uses_profile(
            &format!(r#"msedgewebview2.exe --user-data-dir={p}\EBWebView --foo"#),
            p
        ));
        assert!(command_line_uses_profile(
            &format!(r#"msedgewebview2.exe --user-data-dir={p}"#),
            p
        ));
        assert!(command_line_uses_profile(
            &format!(r#"msedgewebview2.exe --USER-DATA-DIR="{}" --type=gpu"#, p.to_uppercase()),
            p
        ));
        // Prefix trap: session-abc123 must NOT match session-abc1234!
        assert!(!command_line_uses_profile(
            &format!(r#"msedgewebview2.exe --user-data-dir="{p}4""#),
            p
        ));
        assert!(!command_line_uses_profile(
            r#"msedgewebview2.exe --user-data-dir="C:\Other\session-abc123""#,
            p
        ));
    }

    #[test]
    fn security_checks_reject_unowned_traversal_and_junctions() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        std::fs::create_dir_all(&root).unwrap();

        let good = root.join("session-Ab12");
        std::fs::create_dir_all(&good).unwrap();
        assert!(safe_folder(&root, &good).is_ok());

        // Non-session prefix, empty suffix, bad chars, nested folder, parent escape.
        for bad in [
            root.join("unrelated-123"),
            root.join("session-"),
            root.join("session-bad_name"),
            good.join("session-nested"),
            root.join("..").join("session-escape"),
        ] {
            let _ = std::fs::create_dir_all(&bad);
            assert!(safe_folder(&root, &bad).is_err(), "must reject {}", bad.display());
        }

        // Junction inside an owned session folder must be refused without touching target!
        let external = tmp.path().join("external-target");
        std::fs::create_dir_all(&external).unwrap();
        let sentinel = external.join("keep.txt");
        std::fs::write(&sentinel, b"precious").unwrap();

        let junction = good.join("link");
        let status = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&junction)
            .arg(&external)
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J failed");
        assert!(clean(&root, &good).is_err(), "clean must refuse junction inside session");
        assert!(sentinel.exists(), "junction target must never be deleted");

        // Junction directly as a session folder must also be refused.
        let session_junction = root.join("session-Junc99");
        let status = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&session_junction)
            .arg(&external)
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J session failed");
        assert!(safe_folder(&root, &session_junction).is_err(), "must reject junction session");
        assert!(sentinel.exists(), "external sentinel still intact");

        // Remove junctions before tempdir cleanup.
        let _ = std::fs::remove_dir(&junction);
        let _ = std::fs::remove_dir(&session_junction);
    }

    /// LF-10 proof: the Rust guard starts quickly, holds ~2-4 MB private RAM (vs ~63 MB PowerShell),
    /// consumes ~0 ms idle CPU (blocking in WaitForMultipleObjects, no 100 ms polling), cleans stale
    /// orphaned sessions while sparing live/unrelated ones, and deletes the session folder on owner exit.
    #[test]
    fn rust_guard_idle_footprint_and_cleanup_on_owner_exit() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Orbiters-QR-Web-owned-v1");
        std::fs::create_dir_all(&root).unwrap();

        let owned = root.join("session-Live1");
        let stale = root.join("session-Stale2");
        let active_other = root.join("session-Other3");
        let unrelated = root.join("unrelated-Keep4");
        for d in [&owned, &stale, &active_other, &unrelated] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(owned.join("owner.lock"), b"").unwrap();
        std::fs::write(stale.join("owner.lock"), b"").unwrap();
        std::fs::write(stale.join("data.bin"), b"stale").unwrap();
        // Hold exclusive lock on `active_other` so the guard must spare it.
        let _other_lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .share_mode(1)
            .open(active_other.join("owner.lock"))
            .unwrap();

        // Spawn a dummy owner process that stays alive until we terminate it.
        let mut owner = Command::new("cmd")
            .args(["/C", "ping -n 60 127.0.0.1 >NUL"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();

        let started = Instant::now();
        let mut guard = spawn_guard(&root, &owned, owner.id()).unwrap();
        assert!(
            wait_until(Duration::from_secs(5), || owned.join("ready").exists()),
            "guard did not write ready marker"
        );
        let ready_ms = started.elapsed().as_millis();

        // Stale session is cleaned; active_other and unrelated remain intact.
        assert!(wait_until(Duration::from_secs(5), || !stale.exists()), "stale session not cleaned");
        assert!(active_other.exists(), "locked sibling session must stay");
        assert!(unrelated.exists(), "unrelated folder must stay");

        // Measure idle CPU over 1.0 s and private RAM while blocking in WaitForMultipleObjects.
        std::thread::sleep(Duration::from_millis(100));
        let cpu_before = process_cpu_100ns(&guard);
        std::thread::sleep(Duration::from_secs(1));
        let cpu_after = process_cpu_100ns(&guard);
        let idle_cpu_ms = (cpu_after.saturating_sub(cpu_before)) as f64 / 10_000.0;
        let private_mb = process_private_bytes(&guard) as f64 / (1024.0 * 1024.0);
        println!("LF-10 guard metrics: ready={ready_ms} ms, idle_cpu_1s={idle_cpu_ms:.2} ms, private={private_mb:.2} MB");
        assert!(idle_cpu_ms < 20.0, "guard burned {idle_cpu_ms:.2} ms CPU while idle (expected ~0 ms)");
        assert!(private_mb < 25.0, "guard used {private_mb:.2} MB private RAM (expected ~2-5 MB, vs 63 MB PowerShell)");

        // Kill owner process -> guard wakes immediately on owner handle and removes `owned`.
        let _ = owner.kill();
        let _ = owner.wait();
        assert!(wait_until(Duration::from_secs(10), || !owned.exists()), "owned session not cleaned after owner exit");
        let status = guard.wait().unwrap();
        assert!(status.success(), "guard exited with {status:?}");
        assert!(active_other.exists() && unrelated.exists());
    }

    #[test]
    fn rust_guard_cleans_on_done_and_delayed_unlock_and_bootstrap_orphan() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Orbiters-QR-Web-owned-v1");
        std::fs::create_dir_all(&root).unwrap();

        let owned = root.join("session-Done1");
        let delayed = root.join("session-Delay2");
        let orphan = root.join("session-Orphan3");
        for d in [&owned, &delayed, &orphan] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(owned.join("owner.lock"), b"").unwrap();
        std::fs::write(delayed.join("owner.lock"), b"").unwrap();
        // Hold an exclusive lock on a file inside `delayed` so initial clean fails until unlocked.
        let locked_file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .share_mode(0)
            .open(delayed.join("locked.bin"))
            .unwrap();
        // Make `orphan` (without owner.lock) older than 30 s (FILE_FLAG_BACKUP_SEMANTICS opens a directory on Windows).
        let old = SystemTime::now() - Duration::from_secs(60);
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        let dir_handle = OpenOptions::new()
            .write(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(&orphan)
            .unwrap();
        dir_handle.set_modified(old).unwrap();
        drop(dir_handle);

        let mut guard = spawn_guard(&root, &owned, std::process::id()).unwrap();
        assert!(wait_until(Duration::from_secs(5), || owned.join("ready").exists()));
        assert!(wait_until(Duration::from_secs(5), || !orphan.exists()), "aged bootstrap orphan not cleaned");
        assert!(delayed.exists(), "locked file must block initial deletion");
        drop(locked_file);
        assert!(wait_until(Duration::from_secs(5), || !delayed.exists()), "delayed unlock folder not cleaned");

        // Signal normal completion via `done` while owner (this test process) stays alive.
        std::fs::write(owned.join("done"), b"").unwrap();
        assert!(wait_until(Duration::from_secs(5), || !owned.exists()), "owned folder not cleaned on done");
        let status = guard.wait().unwrap();
        assert!(status.success());
    }
}
