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

/// Whether a program of this name is the tool, or something of its own that may write its database (VRCX-0's logger, an installer).
pub fn is_of(tool: Tool, program: &str) -> bool {
    let name = program.to_ascii_lowercase();
    match tool {
        Tool::Vrcx => name.starts_with("vrcx") && !name.starts_with("vrcx-0"), // i18n: not shown (program names)
        Tool::Vrcx0 => name.starts_with("vrcx-0"), // i18n: not shown (program names)
        _ => name.starts_with("vrcnext"), // i18n: not shown (program names)
    }
}

/// Whether the tool runs, for anyone on this computer (none: the system would not say).
pub fn runs(tool: Tool) -> Option<bool> {
    let names = programs()?;
    Some(names.iter().any(|n| is_of(tool, n)))
}

#[cfg(windows)]
fn programs() -> Option<Vec<String>> {
    crate::launcher_seen::programs()
}

#[cfg(target_os = "macos")]
fn programs() -> Option<Vec<String>> {
    crate::mac_process::programs()
}

#[cfg(target_os = "linux")]
fn programs() -> Option<Vec<String>> {
    let all = crate::processes::all();
    // An app image runs under a name of its own; its file says what it is.
    (!all.is_empty()).then(|| all.into_iter().flat_map(|p| [Some(p.name), p.exe.and_then(|e| Some(e.file_name()?.to_string_lossy().into_owned()))]).flatten().collect())
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn programs() -> Option<Vec<String>> {
    None
}
