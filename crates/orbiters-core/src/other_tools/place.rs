//! Where a tool's database is, and whether the tool runs.

use super::{Tool, Why};
use std::path::Path;

/// Folders that cloud and sync programs carry, by how their names begin (lower case).
const CARRIED: &[&str] = &[
    "onedrive", "dropbox", "google drive", "googledrive", "my drive", "icloud", "iclouddrive", "com~apple~clouddocs", "mobile documents", "cloudstorage", "nextcloud", "owncloud", "pcloud", "mega", "megasync", "syncthing", "box sync", // i18n: not shown (folder names)
    "proton drive", "seafile", "resilio", // i18n: not shown (folder names)
];
/// What those programs leave in the folder they carry.
const MARKS: &[&str] = &[".stfolder", ".stignore", ".dropbox", ".dropbox.cache", ".nextcloudsync.log", ".owncloudsync.log", ".sync"]; // i18n: not shown (file names)

/// Why the database at `path` cannot be locked as SQLite needs (none: it can).
pub fn trouble(path: &Path) -> Option<Why> {
    // Where it really is, links and junctions followed.
    let Ok(real) = path.canonicalize() else { return Some(Why::Failed) };
    for at in [path, real.as_path()] {
        if on_network(at) {
            return Some(Why::Network);
        }
        let Some(folder) = at.parent() else { continue };
        let carried = |name: &str| {
            let name = name.to_lowercase();
            CARRIED.iter().any(|c| name.strip_prefix(c).is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric())))
        };
        if folder.components().any(|c| carried(&c.as_os_str().to_string_lossy())) || folder.ancestors().any(|a| MARKS.iter().any(|m| a.join(m).exists())) || in_cloud(at) {
            return Some(Why::Synced);
        }
    }
    None
}

#[cfg(windows)]
fn on_network(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    const DRIVE_FIXED: u32 = 3;
    match path.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) => {
                let root = [u16::from(d), u16::from(b':'), u16::from(b'\\'), 0];
                // SAFETY: a text that ends with 0, only read.
                unsafe { GetDriveTypeW(root.as_ptr()) != DRIVE_FIXED }
            }
            _ => true,
        },
        _ => true,
    }
}

#[cfg(target_os = "macos")]
fn on_network(path: &Path) -> bool {
    statfs(path).is_none_or(|s| s.f_flags & libc::MNT_LOCAL as u32 == 0)
}

#[cfg(target_os = "linux")]
fn on_network(path: &Path) -> bool {
    // NFS, SMB 1 to 3, 9p, FUSE (sshfs, rclone, a cloud's mount), AFS, Ceph.
    const FAR: [u32; 8] = [0x6969, 0x517B, 0xFF53_4D42, 0xFE53_4D42, 0x0102_1997, 0x6573_5546, 0x5346_414F, 0x00C3_6400];
    statfs(path).is_none_or(|s| FAR.contains(&(s.f_type as u32)))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn statfs(path: &Path) -> Option<libc::statfs> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: a path that ends with 0 and a struct of ours, read only when the call says it filled it.
    unsafe {
        let mut s: libc::statfs = std::mem::zeroed();
        (libc::statfs(path.as_ptr(), &mut s) == 0).then_some(s)
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn on_network(_: &Path) -> bool {
    true
}

/// A file a cloud keeps, wherever its folder is: Windows marks it (kept here always, freed when needed, or not here at all).
#[cfg(windows)]
fn in_cloud(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    const MARKED: u32 = 0x1000 | 0x4_0000 | 0x8_0000 | 0x10_0000 | 0x40_0000;
    std::fs::metadata(path).map_or(true, |m| m.file_attributes() & MARKED != 0)
}

#[cfg(not(windows))]
fn in_cloud(_: &Path) -> bool {
    false
}

/// What VRCX-0 and its fork both call a program of theirs: either may be the one that runs.
const BOTH: [&str; 2] = ["vrcx-0-logger", "vrcx-0-headless"]; // i18n: not shown (program names)

/// Whether a program of this name is the tool, or something of its own that may write its database (VRCX-0's logger, an installer). VRCX's file is
/// also that of VRCXF, VRCX-Jirai, BetterVRCX and VRCX-Pro (with its `VRCX-Pro.Backend.exe`).
pub fn is_of(tool: Tool, program: &str) -> bool {
    let name = program.to_ascii_lowercase();
    match tool {
        Tool::Vrcx => name.contains("vrcx") && !name.contains("vrcx-0"), // i18n: not shown (program names)
        Tool::Vrcx0 => name.contains("vrcx-0") && !name.contains("vrcx-0-nanashi"), // i18n: not shown (program names)
        Tool::Vrcx0Nanashi => name.contains("vrcx-0-nanashi") || BOTH.iter().any(|b| name.contains(b)), // i18n: not shown (program names)
        _ => name.starts_with("vrcnext"), // i18n: not shown (program names)
    }
}

/// Whether a program other than this one has the database at `path`, or its log, open (none: the system would not say). Whatever its name: the
/// file is what matters. A program of another user, or one of higher rights, may stay unseen on a Mac and on Linux; the names tell those.
pub fn held(path: &Path) -> Option<bool> {
    let files: Vec<std::path::PathBuf> = ["", "-wal", "-shm"]
        .iter()
        .map(|end| {
            let mut p = path.as_os_str().to_owned();
            p.push(end);
            p.into()
        })
        .filter(|p: &std::path::PathBuf| p.is_file())
        .collect();
    let own = std::process::id();
    Some(holders(&files)?.into_iter().any(|pid| pid != own))
}

/// The programs that have one of `files` open, by the Restart Manager, as installers ask; it needs no rights of an administrator.
#[cfg(windows)]
fn holders(files: &[std::path::PathBuf]) -> Option<Vec<u32>> {
    use std::os::windows::ffi::OsStrExt;
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Holder {
        pid: u32,
        started: [u32; 2],
        app: [u16; 256],
        service: [u16; 64],
        kind: i32,
        status: u32,
        session: u32,
        restartable: i32,
    }
    #[link(name = "rstrtmgr", kind = "raw-dylib")]
    extern "system" {
        fn RmStartSession(session: *mut u32, flags: u32, key: *mut u16) -> u32;
        fn RmRegisterResources(session: u32, files: u32, names: *const *const u16, apps: u32, of_apps: *const std::ffi::c_void, services: u32, of_services: *const *const u16) -> u32;
        fn RmGetList(session: u32, needed: *mut u32, count: *mut u32, list: *mut Holder, reasons: *mut u32) -> u32;
        fn RmEndSession(session: u32) -> u32;
    }
    const MORE: u32 = 234;
    struct Session(u32);
    impl Drop for Session {
        fn drop(&mut self) {
            // SAFETY: a session this began, ended once.
            unsafe { RmEndSession(self.0) };
        }
    }
    let names: Vec<Vec<u16>> = files.iter().map(|f| f.as_os_str().encode_wide().chain([0]).collect()).collect();
    let names: Vec<*const u16> = names.iter().map(|n| n.as_ptr()).collect();
    let mut key = [0u16; 33];
    let mut session = 0;
    // SAFETY: a number and a buffer of the length the call asks for (32 and a 0), both ours.
    if unsafe { RmStartSession(&mut session, 0, key.as_mut_ptr()) } != 0 {
        return None;
    }
    let session = Session(session);
    // SAFETY: as many texts as said, each ending with 0, that live until the call is back; no apps, no services.
    if unsafe { RmRegisterResources(session.0, names.len() as u32, names.as_ptr(), 0, std::ptr::null(), 0, std::ptr::null()) } != 0 {
        return None;
    }
    let mut room = 16u32;
    // More may open it between two calls.
    for _ in 0..4 {
        // SAFETY: a struct of numbers only.
        let mut list = vec![unsafe { std::mem::zeroed::<Holder>() }; room as usize];
        let (mut needed, mut count, mut reasons) = (0, room, 0);
        // SAFETY: a list of `count` places, and three numbers, all ours.
        match unsafe { RmGetList(session.0, &mut needed, &mut count, list.as_mut_ptr(), &mut reasons) } {
            0 => return Some(list.iter().take(count as usize).map(|h| h.pid).collect()),
            MORE => room = needed + 8,
            _ => return None,
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn holders(files: &[std::path::PathBuf]) -> Option<Vec<u32>> {
    use std::os::unix::ffi::OsStrExt;
    extern "C" {
        fn proc_listpidspath(kind: u32, info: u32, path: *const libc::c_char, flags: u32, buffer: *mut libc::c_void, size: i32) -> i32;
    }
    const ALL: u32 = 1;
    // Not those that only wait for word of a change.
    const NOT_WATCHERS: u32 = 2;
    let mut out = Vec::new();
    for f in files {
        let path = std::ffi::CString::new(f.as_os_str().as_bytes()).ok()?;
        let mut pids = [0i32; 256];
        // SAFETY: a path that ends with 0 and a buffer of ours with its size in bytes.
        let bytes = unsafe { proc_listpidspath(ALL, 0, path.as_ptr(), NOT_WATCHERS, pids.as_mut_ptr().cast(), std::mem::size_of_val(&pids) as i32) };
        if bytes < 0 {
            return None;
        }
        out.extend(pids.iter().take(bytes as usize / 4).filter(|p| **p > 0).map(|p| *p as u32));
    }
    Some(out)
}

#[cfg(target_os = "linux")]
fn holders(files: &[std::path::PathBuf]) -> Option<Vec<u32>> {
    let files: Vec<_> = files.iter().filter_map(|f| f.canonicalize().ok()).collect();
    let mut out = Vec::new();
    for p in std::fs::read_dir("/proc").ok()?.flatten() {
        let Some(pid) = p.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        // Another user's are not readable.
        let open = std::fs::read_dir(p.path().join("fd")).into_iter().flatten().flatten().filter_map(|fd| std::fs::read_link(fd.path()).ok());
        if open.into_iter().any(|to| files.contains(&to)) {
            out.push(pid);
        }
    }
    Some(out)
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn holders(_: &[std::path::PathBuf]) -> Option<Vec<u32>> {
    None
}

/// A program that runs.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Program {
    pub pid: u32,
    pub name: String,
    /// What follows the program in its command line (none: the system would not say).
    pub args: Option<String>,
}

/// Whether one of `programs` is the tool. VRCNext starts itself a second time to watch over the first (`--watchdog <its number> …`), which ends
/// right after it: with the first gone, what is left writes nothing. One whose command line cannot be read counts as the tool.
pub(super) fn runs_in(tool: Tool, programs: &[Program]) -> bool {
    let of = |p: &&Program| is_of(tool, &p.name);
    programs.iter().filter(of).any(|p| {
        let watches = p.args.as_deref().and_then(|a| a.trim_start().strip_prefix("--watchdog ")?.split_whitespace().next()?.trim_matches('"').parse::<u32>().ok()); // i18n: not shown (the tool's own word)
        watches.is_none_or(|pid| programs.iter().filter(of).any(|main| main.pid == pid && main.pid != p.pid))
    })
}

/// Whether the tool runs, for anyone on this computer (none: the system would not say).
pub fn runs(tool: Tool) -> Option<bool> {
    let mut programs = programs()?;
    for p in programs.iter_mut().filter(|p| tool == Tool::Vrcnext && p.args.is_none() && is_of(tool, &p.name)) {
        p.args = arguments(p.pid);
    }
    Some(runs_in(tool, &programs))
}

#[cfg(windows)]
fn programs() -> Option<Vec<Program>> {
    Some(crate::launcher_seen::programs()?.into_iter().map(|(pid, name)| Program { pid, name, args: None }).collect())
}

/// The command line of `pid` after its program.
#[cfg(windows)]
fn arguments(pid: u32) -> Option<String> {
    let line = crate::launcher_seen::command_line(pid)?;
    let line = line.trim_start();
    let rest = match line.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"')?.1,
        None => line.split_once(' ').map_or("", |(_, rest)| rest),
    };
    Some(rest.to_string())
}

#[cfg(not(windows))]
fn arguments(_: u32) -> Option<String> {
    None
}

#[cfg(target_os = "macos")]
fn programs() -> Option<Vec<Program>> {
    Some(crate::mac_process::programs()?.into_iter().map(|name| Program { pid: 0, name, args: None }).collect())
}

#[cfg(target_os = "linux")]
fn programs() -> Option<Vec<Program>> {
    let all = crate::processes::all();
    // An app image runs under a name of its own; its file says what it is.
    (!all.is_empty()).then(|| {
        all.into_iter()
            .flat_map(|p| {
                let args = p.args.get(1..).map(|a| a.join(" "));
                let file = p.exe.and_then(|e| Some(e.file_name()?.to_string_lossy().into_owned()));
                [Some(p.name), file].into_iter().flatten().map(move |name| Program { pid: p.pid, name, args: args.clone() })
            })
            .collect()
    })
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn programs() -> Option<Vec<Program>> {
    None
}
