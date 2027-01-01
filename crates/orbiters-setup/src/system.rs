//! What the setup asks of Windows: the processes running from the install folder and the app's quit request, the
//! installed-apps entry and the start with Windows (the person's own part of the registry), the shortcuts, free
//! space, and starting a program on its own; and of SteamVR, its start of the app.

use orbiters_update::{windows_start, APP_EXE, DISPLAY_NAME, PUBLISHER, SETUP_EXE, UNINSTALL_KEY};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::{w, Interface, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW, RegDeleteKeyW, RegDeleteTreeW, RegGetValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_DWORD,
    REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, OpenEventW, OpenProcess, QueryFullProcessImageNameW, SetEvent, TerminateProcess, WaitForSingleObject, EVENT_MODIFY_STATE, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};

/// The setup sandbox (`orbiters_update::setup_sandbox`): this process's registry is a private hive in its folder from
/// here on (`RegLoadAppKey`, no administrator rights, nothing of the person's registry opened, nor seen by any other
/// program), as `HKEY_CURRENT_USER` (`RegOverridePredefKey`). Called first, before anything reads or writes it.
pub fn enter_sandbox() -> anyhow::Result<()> {
    if orbiters_update::enter_registry_sandbox()? {
        if let Some(folder) = orbiters_update::setup_sandbox() {
            eprintln!("setup sandbox: {}", folder.display()); // i18n: not shown (a test's log line)
        }
    }
    Ok(())
}

fn sandboxed() -> bool {
    orbiters_update::setup_sandbox().is_some()
}

/// What this process loads by name from now on is Windows' own, not a file of that name beside this program. (The image load policy
/// `PreferSystem32Images` does the same and is not used: every program started from here would have it too, N4N0 and the games it starts
/// with it, and those do bring libraries of their own.)
pub fn windows_libraries_first() {
    #[link(name = "kernel32")]
    extern "system" {
        fn SetDefaultDllDirectories(places: u32) -> i32;
    }
    /// `LOAD_LIBRARY_SEARCH_SYSTEM32`.
    const SYSTEM32: u32 = 0x800;
    // SAFETY: a setting of this process, given as a number.
    unsafe { SetDefaultDllDirectories(SYSTEM32) };
}

/// A handle closed when it goes.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Another process of this program, held by its handle: its number may be another's once it is gone.
pub struct Watched(Owned);

impl Watched {
    pub fn open(pid: u32) -> Option<Self> {
        // SAFETY: the handle is closed when this goes.
        unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok().map(|h| Self(Owned(h)))
    }

    /// What it ended with, once it has within `limit`.
    pub fn code(&self, limit: Duration) -> Option<u32> {
        let mut code = 0;
        // SAFETY: a handle of ours, open while this runs, and a number of this frame.
        unsafe {
            (WaitForSingleObject(self.0 .0, limit.as_millis() as u32) == WAIT_OBJECT_0).then_some(())?;
            GetExitCodeProcess(self.0 .0, &mut code).ok()?;
        }
        Some(code)
    }

    /// Ends it if it is there yet, and gives it a moment to be gone.
    pub fn end(&self) {
        // SAFETY: a handle of ours, open while this runs.
        unsafe {
            let _ = TerminateProcess(self.0 .0, 1);
            let _ = WaitForSingleObject(self.0 .0, 2000);
        }
    }
}

/// Windows is shutting down, or the person's session ends.
pub fn windows_ends() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};
    // SAFETY: a query.
    unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
}

/// A path as Windows compares them: absolute, lower case, `\` between folders.
fn key(path: &Path) -> String {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    path.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// The processes running one of `programs` (this install's own, by exact path: PROJECTS-15), but this one: the app, its
/// window and overlay, and the workers it started (the capture worker may still be saving a recording after the app
/// quit). A program of someone else's in the same folder, or in a folder in it, is not one of them.
pub fn processes_of(programs: &[PathBuf]) -> Vec<u32> {
    running_of(programs).into_iter().map(|(pid, _)| pid).collect()
}

/// Whether the app itself (`orbiters-desktop.exe` at the top of `dir`: the tray service, its window or overlay) runs:
/// the one a quit request reaches is then this install's.
pub fn app_runs_from(dir: &Path) -> bool {
    !running_of(&[dir.join(APP_EXE)]).is_empty()
}

/// The processes running one of `programs`, with their programs.
fn running_of(programs: &[PathBuf]) -> Vec<(u32, PathBuf)> {
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    let wanted: Vec<String> = programs.iter().map(|p| key(p)).collect();
    let me = std::process::id();
    let mut found = Vec::new();
    if wanted.is_empty() {
        return found;
    }
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
        let snapshot = Owned(snapshot);
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot.0, &mut entry).is_ok();
        while more {
            let pid = entry.th32ProcessID;
            if pid != me && pid > 4 {
                if let Some(image) = image_of(pid) {
                    if wanted.contains(&key(&image)) {
                        found.push((pid, image));
                    }
                }
            }
            more = Process32NextW(snapshot.0, &mut entry).is_ok();
        }
    }
    found
}

/// The program a process runs.
fn image_of(pid: u32) -> Option<PathBuf> {
    unsafe {
        let process = Owned(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let mut buf = vec![0u16; 32768];
        let mut len = buf.len() as u32;
        QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
    }
}

/// Asks the running app to quit as its own Quit does (it finishes saving a recording first): what
/// `orbiters-desktop --quit` sends. False when no app runs to hear it.
pub fn ask_app_to_quit() -> bool {
    // The quit request is the person's app's (its name has no folder in it): never sent from the setup sandbox.
    if sandboxed() {
        return false;
    }
    unsafe {
        match OpenEventW(EVENT_MODIFY_STATE, false, w!("Local\\OrbitersDesktop.Quit")) {
            Ok(event) => {
                let event = Owned(event);
                SetEvent(event.0).is_ok()
            }
            Err(_) => false,
        }
    }
}

/// Waits up to `limit` for process `pid` to end; true once it has (or when there is no such process).
pub fn wait_for_exit(pid: u32, limit: Duration) -> bool {
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else { return true };
        let process = Owned(process);
        WaitForSingleObject(process.0, limit.as_millis().min(u32::MAX as u128 - 1) as u32) == WAIT_OBJECT_0
    }
}

/// Waits for every process running one of `programs` to end, up to `limit`; true once none is left. `stop` ends it early.
pub fn wait_for_programs(programs: &[PathBuf], limit: Duration, stop: impl Fn() -> bool) -> bool {
    let until = Instant::now() + limit;
    loop {
        let running = processes_of(programs);
        if running.is_empty() {
            return true;
        }
        if Instant::now() >= until || stop() {
            return false;
        }
        for pid in running {
            if wait_for_exit(pid, Duration::from_millis(250)) {
                break;
            }
        }
    }
}

/// The exit code of a program [`terminate_programs`] ended: the app's report of that run then says the setup closed it
/// (`orbiters-core`'s `diagnostics::witness`), where 1 is Task Manager's too.
const CLOSED_BY_SETUP: u32 = 0x4E34_0001;

/// Ends the processes running one of `programs` (the person chose, in the window, to close what would not close). The
/// program is checked again on the handle that ends it: a number reused by another process meanwhile is left alone.
pub fn terminate_programs(programs: &[PathBuf]) {
    let wanted: Vec<String> = programs.iter().map(|p| key(p)).collect();
    // The app itself first: its capture worker sees it end and writes down with which code (`orbiters-core`'s `diagnostics::witness`), then
    // leaves by itself. Ended side by side, nothing was left to say that the setup had closed the app.
    let (app, others): (Vec<PathBuf>, Vec<PathBuf>) = programs.iter().cloned().partition(|p| p.file_stem().is_some_and(|n| n.eq_ignore_ascii_case("orbiters-desktop")));
    terminate(&app, &wanted);
    wait_for_programs(&others, Duration::from_secs(2), || false);
    terminate(&others, &wanted);
}

fn terminate(programs: &[PathBuf], wanted: &[String]) {
    for pid in processes_of(programs) {
        unsafe {
            if let Ok(process) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                let process = Owned(process);
                let mut buf = vec![0u16; 32768];
                let mut len = buf.len() as u32;
                if QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_err() {
                    continue;
                }
                if !wanted.contains(&key(Path::new(&String::from_utf16_lossy(&buf[..len as usize])))) {
                    continue;
                }
                let _ = TerminateProcess(process.0, CLOSED_BY_SETUP);
                WaitForSingleObject(process.0, 5000);
            }
        }
    }
}

/// Bytes free for this person on the drive of `dir` (or the nearest folder above it that exists).
pub fn free_space(dir: &Path) -> Option<u64> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let existing = dir.ancestors().find(|d| d.is_dir())?;
    let mut free = 0u64;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(existing.as_os_str()), Some(&mut free), None, None).ok()? };
    Some(free)
}

/// Starts `program` on its own (not a child that ends with the setup), from its folder.
pub fn launch(program: &Path, args: &[&str]) -> std::io::Result<()> {
    launch_within(program, args, orbiters_update::starts::FREE_WITHIN)
}

/// [`launch`], for what may as well not start: nobody waits while somebody else has its file.
pub fn launch_or_not(program: &Path, args: &[&str]) -> std::io::Result<()> {
    launch_within(program, args, Duration::ZERO)
}

fn launch_within(program: &Path, args: &[&str], within: Duration) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    let mut cmd = std::process::Command::new(program);
    cmd.args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    if let Some(dir) = program.parent() {
        cmd.current_dir(dir);
    }
    // A new process group: Ctrl+C in a console the setup was started from does not reach it.
    cmd.creation_flags(0x0000_0200);
    // (an update's app was written a moment ago: an antivirus that looks at it has Windows refuse it meanwhile)
    orbiters_update::starts::when_free(within, || true, || cmd.spawn()).0.map(drop)
}

/// Removes `file` once this program has ended (a program cannot remove itself while it runs): a hidden `cmd` waits a
/// couple of seconds, then deletes it.
pub fn delete_after_exit(file: &Path) {
    delete_after_exit_with(file, &[]);
}

/// The same, then each of `folders` in order, if it is empty by then (`rmdir` without `/s` removes nothing else).
pub fn delete_after_exit_with(file: &Path, folders: &[&Path]) {
    use std::os::windows::process::CommandExt;
    let mut line = format!("/d /c ping -n 3 127.0.0.1 >nul & del /f /q \"{}\"", file.display());
    for folder in folders {
        line.push_str(&format!(" & rmdir \"{}\"", folder.display())); // i18n: not shown (a command line)
    }
    let system = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let _ = std::process::Command::new(system.join("System32").join("cmd.exe"))
        .raw_arg(line)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .spawn();
}

/// A registry key of the person's, opened for writing (made when missing), closed when it goes.
struct Key(HKEY);

impl Key {
    fn create(path: &str) -> anyhow::Result<Self> {
        let mut key = HKEY::default();
        unsafe {
            RegCreateKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_WRITE, None, &mut key, None).ok()?
        };
        Ok(Self(key))
    }

    fn set_text(&self, name: &str, value: &str) -> anyhow::Result<()> {
        let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes: Vec<u8> = wide.iter().flat_map(|c| c.to_le_bytes()).collect();
        unsafe { RegSetValueExW(self.0, &HSTRING::from(name), None, REG_SZ, Some(&bytes)).ok()? };
        Ok(())
    }

    fn set_number(&self, name: &str, value: u32) -> anyhow::Result<()> {
        unsafe { RegSetValueExW(self.0, &HSTRING::from(name), None, REG_DWORD, Some(&value.to_le_bytes())).ok()? };
        Ok(())
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

/// A text value of the person's registry.
pub(crate) fn read_text(path: &str, name: &str) -> Option<String> {
    let mut buf = vec![0u16; 4096];
    let mut size = (buf.len() * 2) as u32;
    let status = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size))
    };
    if status.is_err() {
        return None;
    }
    let len = (size as usize / 2).saturating_sub(1).min(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// Where Windows' installed apps say Orbiters - N4N0 is.
pub fn registered_dir() -> Option<PathBuf> {
    read_text(UNINSTALL_KEY, "InstallLocation").filter(|d| !d.is_empty()).map(PathBuf::from)
}

/// The app's entry in Windows' installed apps (Settings, Apps): its name, icon, version, size, and how to uninstall.
pub fn register(dir: &Path, version: &str, size_bytes: u64) -> anyhow::Result<()> {
    let key = Key::create(UNINSTALL_KEY)?;
    let setup = dir.join(SETUP_EXE);
    key.set_text("DisplayName", DISPLAY_NAME)?;
    key.set_text("DisplayVersion", version)?;
    key.set_text("Publisher", PUBLISHER)?; // i18n: not shown (a registry value name)
    key.set_text("DisplayIcon", &format!("{},0", dir.join(APP_EXE).display()))?;
    key.set_text("InstallLocation", &dir.display().to_string())?;
    key.set_text("UninstallString", &format!("\"{}\" --uninstall", setup.display()))?;
    key.set_text("QuietUninstallString", &format!("\"{}\" --uninstall --silent", setup.display()))?;
    key.set_text("URLInfoAbout", "https://orbiters.cc")?;
    key.set_text("HelpLink", "https://orbiters.cc")?;
    let today = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    key.set_text("InstallDate", &format!("{:04}{:02}{:02}", today.year(), today.month() as u8, today.day()))?;
    // In kilobytes.
    key.set_number("EstimatedSize", size_bytes.div_ceil(1024).min(u32::MAX as u64) as u32)?;
    key.set_number("NoModify", 1)?;
    key.set_number("NoRepair", 1)?;
    Ok(())
}

/// A double click on an `.automation` file opens it in the app in `dir`, for this person. Another program that has that ending keeps it: the app
/// is then one of those Windows offers.
pub fn open_automations_with(dir: &Path) -> anyhow::Result<()> {
    use orbiters_update::{AUTOMATION_CLASS, AUTOMATION_END, AUTOMATION_KEY};
    let exe = dir.join(APP_EXE);
    Key::create(AUTOMATION_KEY)?.set_text("", &format!("{DISPLAY_NAME} automation"))?; // i18n: not shown (a registry value)
    Key::create(&format!(r"{AUTOMATION_KEY}\DefaultIcon"))?.set_text("", &format!("{},0", exe.display()))?;
    Key::create(&format!(r"{AUTOMATION_KEY}\shell\open\command"))?.set_text("", &format!("\"{}\" \"%1\"", exe.display()))?;
    Key::create(&format!(r"{AUTOMATION_END}\OpenWithProgids"))?.set_text(AUTOMATION_CLASS, "")?;
    if read_text(AUTOMATION_END, "").is_none_or(|other| other.is_empty() || other == AUTOMATION_CLASS) {
        Key::create(AUTOMATION_END)?.set_text("", AUTOMATION_CLASS)?;
    }
    Ok(())
}

/// The app's own links (`orbiters-n4n0://…`, contracts `Docs/automations.md`) open it, for this person. The program takes the two there are and
/// nothing else that is written in one.
pub fn open_links_with(dir: &Path) -> anyhow::Result<()> {
    use orbiters_update::LINK_KEY;
    let exe = dir.join(APP_EXE);
    let key = Key::create(LINK_KEY)?;
    key.set_text("", &format!("URL:{DISPLAY_NAME}"))?;
    key.set_text("URL Protocol", "")?; // i18n: not shown (a registry value)
    Key::create(&format!(r"{LINK_KEY}\DefaultIcon"))?.set_text("", &format!("{},0", exe.display()))?;
    Key::create(&format!(r"{LINK_KEY}\shell\open\command"))?.set_text("", &format!("\"{}\" \"%1\"", exe.display()))?;
    Ok(())
}

/// Whether the person's registry has `path` (`HKCU`).
pub(crate) fn has_key(path: &str) -> bool {
    use windows::Win32::System::Registry::{RegOpenKeyExW, KEY_READ};
    let mut key = HKEY::default();
    let opened = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, KEY_READ, &mut key) };
    if opened.is_ok() {
        unsafe {
            let _ = RegCloseKey(key);
        }
    }
    opened.is_ok()
}

/// Removes the key `path` of the person's registry with all under it; true when it was there and is gone.
pub(crate) fn delete_key(path: &str) -> bool {
    if !has_key(path) {
        return false;
    }
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(path));
        let _ = RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(path));
    }
    !has_key(path)
}

/// Removes the value `name` of the key `path`; true when it was there and is gone.
pub(crate) fn delete_value(path: &str, name: &str) -> bool {
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name)).is_ok() }
}

/// SteamVR and VRChat, when one of their programs runs: read from the list of processes by program name, never closed.
pub(crate) fn others_running() -> Vec<crate::uninstall::Other> {
    use crate::uninstall::Other;
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    let mut found = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
        let snapshot = Owned(snapshot);
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot.0, &mut entry).is_ok();
        while more {
            let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_ascii_lowercase();
            let other = match name.as_str() {
                "vrserver.exe" | "vrmonitor.exe" | "vrcompositor.exe" => Some(Other::SteamVr),
                "vrchat.exe" => Some(Other::VrChat),
                _ => None,
            };
            if let Some(other) = other.filter(|o| !found.contains(o)) {
                found.push(other);
            }
            more = Process32NextW(snapshot.0, &mut entry).is_ok();
        }
    }
    found
}

/// Runs `program` with `args` without a window and waits for it, `limit` at most (then it is ended, by its own handle): the
/// lines it wrote.
pub(crate) fn run_for_lines(program: &Path, args: &[&str], limit: Duration) -> Result<Vec<String>, String> {
    use std::io::Read as _;
    use std::os::windows::process::CommandExt;
    let mut child = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut out = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(out) = out.as_mut() {
            let _ = out.read_to_string(&mut text);
        }
        text
    });
    let until = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(orbiters_i18n::tr("It did not answer in time.").to_string());
            }
        }
    }
    let text = reader.join().unwrap_or_default();
    Ok(text.lines().map(str::to_string).filter(|l| !l.trim().is_empty()).collect())
}

/// The fixed disks' roots (`C:\`, `D:\`).
pub(crate) fn fixed_disks() -> Vec<PathBuf> {
    use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| format!("{}:\\", (b'A' + i) as char))
        .filter(|root| unsafe { GetDriveTypeW(&HSTRING::from(root.as_str())) } == 3)
        .map(PathBuf::from)
        .collect()
}

/// Where an automatic update that had to wait is tried again: once, at the person's next sign-in (verifier, point 6).
const RUN_ONCE: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
const UPDATE_RETRY: &str = "OrbitersN4N0UpdateRetry";

/// Has Windows run `command` once at the next sign-in (an update the app kept from finishing).
pub fn schedule_update_retry(command: &str) -> anyhow::Result<()> {
    Key::create(RUN_ONCE)?.set_text(UPDATE_RETRY, command)
}

/// The retry is not needed any more (the update went through).
pub fn cancel_update_retry() {
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(RUN_ONCE), &HSTRING::from(UPDATE_RETRY));
    }
}

const RECOVERY: &str = "OrbitersN4N0Recover"; // i18n: not shown (a registry value name)

/// Has Windows run `command` once at the next sign-in: it puts back what a swap that is cut leaves.
pub fn schedule_recovery(command: &str) -> anyhow::Result<()> {
    Key::create(RUN_ONCE)?.set_text(RECOVERY, command)
}

/// No swap is under way any more.
pub fn cancel_recovery() {
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(RUN_ONCE), &HSTRING::from(RECOVERY));
    }
}

/// Starts the app (in the tray, without its window) when the person signs in to Windows, or stops doing so.
pub fn set_start_with_windows(dir: &Path, on: bool) -> anyhow::Result<()> {
    windows_start::set(&dir.join(APP_EXE), on)
}

/// Whether the start with Windows points into `dir` (left alone otherwise: another install's).
pub fn starts_with_windows_from(dir: &Path) -> bool {
    windows_start::program().is_some_and(|program| key(&program).starts_with(&format!("{}\\", key(dir))))
}

/// Has SteamVR start the app in `dir` with itself, or not, when SteamVR runs (it is never started for this): `Ok(false)`
/// when it does not run. The install record keeps the choice, which the app then tells SteamVR the next time it runs.
pub fn set_start_with_steamvr(dir: &Path, on: bool) -> anyhow::Result<bool> {
    // The SteamVR that runs is the person's: the sandbox tells it nothing (the app's settings keep the choice).
    if sandboxed() {
        return Ok(false);
    }
    use orbiters_update::{STEAMVR_APP_KEY, STEAMVR_ARGUMENTS, STEAMVR_DESCRIPTION};
    let Some(path) = orbiters_update::steamvr_manifest_path() else { return Ok(false) };
    let exe = dir.join(APP_EXE);
    let manifest = orbiters_openvr::applications::Manifest {
        key: STEAMVR_APP_KEY,
        binary: &exe,
        arguments: STEAMVR_ARGUMENTS,
        name: DISPLAY_NAME,
        description: STEAMVR_DESCRIPTION,
    };
    orbiters_openvr::applications::set_start_with_steamvr(&manifest, &path, on).map_err(anyhow::Error::msg)
}

/// The setup's "Start with SteamVR" in the app's settings (their `startup` section only): `told` when SteamVR was told
/// already, else the app tells it the next time SteamVR runs. A settings file that cannot be read is left alone.
pub fn remember_start_with_steamvr(on: bool, told: bool) -> anyhow::Result<()> {
    use anyhow::Context as _;
    let path = orbiters_update::app_settings_file().with_context(|| orbiters_i18n::tr("no settings folder"))?;
    let mut settings: serde_json::Value = match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).with_context(|| orbiters_i18n::tr!("{path} cannot be read", path = path.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(e) => return Err(e.into()),
    };
    let fields = settings.as_object_mut().with_context(|| orbiters_i18n::tr!("{path} is not a settings file", path = path.display()))?;
    let startup = fields.entry("startup").or_insert_with(|| serde_json::json!({}));
    anyhow::ensure!(startup.is_object(), "{}", orbiters_i18n::tr!("{path} has another startup section", path = path.display()));
    startup["steamvr"] = serde_json::json!(on);
    startup["steamvr_pending"] = serde_json::json!(!told);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Written beside, then moved over it: a cut write leaves the settings as they were.
    let tmp = path.with_extension("json.setup");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&settings)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

/// SteamVR forgets the app (uninstalling): its start and its manifest go (only the manifest's file when SteamVR is not
/// running: SteamVR drops a manifest whose file is gone).
pub fn forget_steamvr() {
    if sandboxed() {
        return;
    }
    if let Some(path) = orbiters_update::steamvr_manifest_path() {
        orbiters_openvr::applications::forget_application(orbiters_update::STEAMVR_APP_KEY, &path);
    }
}

/// The person's Start menu programs folder, or desktop.
fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0 as *const _));
        text.map(PathBuf::from)
    }
}

/// The person's Start menu programs folder.
pub fn start_menu_folder() -> Option<PathBuf> {
    if let Some(sandbox) = orbiters_update::setup_sandbox() {
        return Some(sandbox.join("Start Menu"));
    }
    known_folder(&windows::Win32::UI::Shell::FOLDERID_Programs)
}

/// The person's desktop.
pub fn desktop_folder() -> Option<PathBuf> {
    if let Some(sandbox) = orbiters_update::setup_sandbox() {
        return Some(sandbox.join("Desktop"));
    }
    known_folder(&windows::Win32::UI::Shell::FOLDERID_Desktop)
}

/// The app's shortcut in the Start menu.
pub fn start_menu_shortcut() -> Option<PathBuf> {
    start_menu_folder().map(|d| d.join(format!("{DISPLAY_NAME}.lnk")))
}

/// The app's shortcut on the desktop.
pub fn desktop_shortcut() -> Option<PathBuf> {
    desktop_folder().map(|d| d.join(format!("{DISPLAY_NAME}.lnk")))
}

/// Writes a shortcut at `at` to the app in `dir`.
pub fn write_shortcut(at: &Path, dir: &Path) -> anyhow::Result<()> {
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    let target = dir.join(APP_EXE);
    unsafe {
        // Once per thread; a second time only says it already is.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(target.as_os_str()))?;
        link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
        link.SetIconLocation(&HSTRING::from(target.as_os_str()), 0)?;
        link.SetDescription(&HSTRING::from(orbiters_i18n::tr("N4N0's menu for VRChat: fast walk, YouTube, calls, 3D pictures, music and the light")))?;
        if let Some(parent) = at.parent() {
            std::fs::create_dir_all(parent)?;
        }
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(at.as_os_str()), true)?;
    }
    Ok(())
}

/// Tells Explorer the shortcuts and icons changed (the Start menu shows the new one at once).
pub fn refresh_shell() {
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// A plain Windows message box, for when the setup's own window cannot open (no usable graphics). `question` asks
/// with OK and Cancel; true for OK.
pub fn message(text: &str, question: bool, error: bool) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDOK, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_OKCANCEL, MB_SETFOREGROUND};
    // (a sandbox's is nobody's to hear; in a build that cannot hold the sound back it is not opened)
    if std::env::var_os(orbiters_home::SANDBOX_VARIABLE).is_some() && !orbiters_ui::no_beep::silence() {
        return false;
    }
    let style = (if question { MB_OKCANCEL } else { MB_OK }) | (if error { MB_ICONERROR } else { MB_ICONINFORMATION }) | MB_SETFOREGROUND;
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(orbiters_i18n::tr("Orbiters - N4N0 setup")), style) == IDOK }
}
