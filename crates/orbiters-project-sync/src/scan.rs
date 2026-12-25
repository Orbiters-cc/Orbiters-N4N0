use super::*;
use std::collections::{HashMap, HashSet};
use std::fs;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    id: (u64, u64, u64),
    len: u64,
    time: u128,
    change: i64,
    exec: bool,
    readonly: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Source {
    pub entry: Entry,
    pub path: PathBuf,
    pub stamp: Option<Stamp>,
    pub made: Option<Vec<u8>>,
    /// Sealed only on this device. The travelling counterpart is in made.
    pub local: Option<Vec<u8>>,
}
impl Source {
    #[cfg(test)]
    pub fn same_after_rename(&self, before: &Self) -> bool {
        // Renaming changes ctime/ChangeTime, but must preserve file id, mtime,
        // attributes and every other field of the original source.
        let mut copy = self.clone();
        if let (Some(a), Some(b)) = (&mut copy.stamp, &before.stamp) {
            a.change = b.change;
        }
        &copy == before
    }
    pub fn disk_hash(&self) -> Id {
        self.local.as_ref().map_or(self.entry.file.hash, |v| *blake3::hash(v).as_bytes())
    }
    pub fn modified(&self) -> u64 {
        self.stamp.as_ref().map_or(0, |s| (s.time / 1_000_000_000) as u64)
    }
    pub fn same_file(&self, f: &fs::File) -> Result<bool> {
        let id = owned::id_of_file(f)?;
        Ok(self.stamp.as_ref().is_some_and(|s| s.id == (id.volume, id.index, id.born)))
    }
    pub fn check(&self) -> Result<()> {
        if let Some(expected) = &self.stamp {
            if &stamp(&self.path)? != expected {
                return Err(Reason::Changed);
            }
        }
        Ok(())
    }
}
static EDITORS: Mutex<Option<Vec<orbiters_projects::editor::Editor>>> = Mutex::new(None);
pub fn sample(worker: bool) {
    let mut list = EDITORS.locked();
    if worker || !cfg!(test) || list.is_none() {
        *list = Some(orbiters_projects::editor::sync_editors());
    }
}
pub fn package_lock(path: &Path) -> Result<fs::File> {
    let lock = orbiters_projects::package_lock::acquire(path).map_err(|_| Reason::Busy)?;
    if fs::read_dir(path)?.any(|e| e.is_ok_and(|v| v.file_name().to_string_lossy().to_ascii_lowercase().starts_with(".orbiters-plan-"))) {
        return Err(Reason::Busy);
    }
    Ok(lock)
}
pub fn closed(path: &Path) -> Result<()> {
    if !path.is_dir() {
        return Err(Reason::Missing);
    }
    if fsx::is_link(path) {
        return Err(Reason::Link);
    }
    if orbiters_projects::editor::sync_in_use(path, EDITORS.locked().get_or_insert_with(orbiters_projects::editor::sync_editors)) {
        return Err(Reason::UnityOpen);
    }
    Ok(())
}
pub fn stamp(path: &Path) -> Result<Stamp> {
    let m = fs::symlink_metadata(path)?;
    if !m.is_file() || owned::is_link(&m) {
        return Err(Reason::Link);
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    let id = {
        use std::os::unix::fs::MetadataExt;
        owned::FileId { volume: m.dev(), index: m.ino(), born: 0 }
    };
    #[cfg(any(not(unix), target_os = "linux"))]
    let id = owned::id_of(path)?;
    #[cfg(unix)]
    let exec = {
        use std::os::unix::fs::PermissionsExt;
        m.permissions().mode() & 0o111 != 0
    };
    #[cfg(not(unix))]
    let exec = false;
    #[cfg(unix)]
    let change = {
        use std::os::unix::fs::MetadataExt;
        m.ctime().wrapping_mul(1_000_000_000).wrapping_add(m.ctime_nsec())
    };
    #[cfg(windows)]
    let change = {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows_sys::Win32::Storage::FileSystem::*;
        let f = fs::OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES).share_mode(7).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path)?;
        let mut info = std::mem::MaybeUninit::<FILE_BASIC_INFO>::uninit();
        // SAFETY: an open file and storage for the requested basic information.
        unsafe {
            if GetFileInformationByHandleEx(f.as_raw_handle(), FileBasicInfo, info.as_mut_ptr().cast(), std::mem::size_of::<FILE_BASIC_INFO>() as u32) == 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            info.assume_init().ChangeTime
        }
    };
    Ok(Stamp { change, id: (id.volume, id.index, id.born), len: m.len(), time: fsx::mtime_ns(&m), exec, readonly: m.permissions().readonly() })
}

pub fn name(s: &str) -> bool {
    valid_rel(s) && (s.is_ascii() || s.nfc().eq(s.chars())) && s.split('/').all(|c| c.len() <= 255 && !c.eq_ignore_ascii_case(templates::INCOMPLETE))
}
pub fn validate<'a>(entries: impl Iterator<Item = &'a Entry>, dest: Option<&Path>) -> Result<size::Need> {
    let mut seen = HashSet::new();
    let mut dirs = HashSet::new();
    let mut last = None;
    let mut required = HashSet::new();
    let mut need = size::Need::default();
    for e in entries {
        let f = &e.file;
        if seen.len() >= MAX_FILES || f.size > MAX_BYTES || need.bytes > MAX_BYTES - f.size {
            return Err(Reason::TooLarge);
        }
        if !name(&f.rel) || dest.is_some_and(|p| p.join(&f.rel).to_string_lossy().encode_utf16().count() >= 260) {
            return Err(Reason::Name);
        }
        if !seen.insert(f.rel.to_uppercase()) {
            return Err(Reason::Collision);
        }
        if last.is_some_and(|v: &str| v >= f.rel.as_str()) {
            return Err(Reason::Invalid);
        }
        last = Some(&f.rel);
        if let Some((parent, _)) = f.rel.rsplit_once('/') {
            if !dirs.contains(parent) {
                return Err(Reason::Invalid);
            }
        }
        let depth = f.rel.split('/').count();
        if f.rel.to_ascii_lowercase().starts_with(".orbiters-plan-")
            || templates::device_metadata(f.rel.rsplit('/').next().unwrap())
            || templates::left_out(f.rel.rsplit('/').next().unwrap(), depth, e.dir, Default::default(), true)
        {
            return Err(Reason::Invalid);
        }
        if e.dir {
            if f.size != 0 || f.hash != [0; 32] || e.exec || e.readonly {
                return Err(Reason::Invalid);
            }
            dirs.insert(f.rel.as_str());
            need.folder();
        } else {
            if matches!(f.rel.as_str(), "Packages/manifest.json" | "ProjectSettings/ProjectVersion.txt" | "ProjectSettings/ProjectSettings.asset") {
                required.insert(&f.rel);
            }
            need.file(f.size)
        }
    }
    for required in ["Assets", "Packages", "ProjectSettings"] {
        if !dirs.contains(required) {
            return Err(Reason::Invalid);
        }
    }
    if required.len() != 3 {
        return Err(Reason::Invalid);
    }
    Ok(need)
}

fn rel(p: &Path) -> Result<String> {
    #[cfg(unix)]
    if let Some(raw) = p.to_str().filter(|s| s.is_ascii() && !s.contains('\\')) {
        return Ok(raw.to_owned());
    }
    let mut parts = Vec::new();
    for part in p {
        let part = part.to_str().ok_or(Reason::Name)?;
        if part.contains('\\') {
            return Err(Reason::Name);
        }
        parts.push(part);
    }
    Ok(parts.join("/").nfc().collect())
}

/// A stored local spelling may be decomposed. Windows can distinguish it
/// from the NFC wire spelling. Only use a cached path inside this project
/// whose normalized relative path is the requested path. Out-of-tree source
/// paths are never used as destinations.
pub fn disk_path(root: &Path, name: &str, cache: &[Source]) -> PathBuf {
    if !name.is_ascii() {
        let mut parent = name;
        loop {
            if let Ok(i) = cache.binary_search_by(|s| s.entry.file.rel.as_str().cmp(parent)) {
                let path = &cache[i].path;
                if path.strip_prefix(root).ok().and_then(|p| rel(p).ok()).as_deref() == Some(parent) {
                    return if name == parent { path.clone() } else { path.join(&name[parent.len() + 1..]) };
                }
            }
            let Some((up, _)) = parent.rsplit_once('/') else { break };
            parent = up;
        }
    }
    root.join(name)
}

/// Duplicate's canonical payload is also the wire view. Only the generated package
/// manifest has synthetic bytes. A second walk catches additions and removals too.
fn portable(root: &Path, stop: Stop<'_>) -> Result<templates::SharedPayload> {
    let mut payload = templates::shared_payload(root, stop).map_err(|_| if stop() { Reason::Paused } else { Reason::Disk })?;
    for name in ["Packages/manifest.json", "Packages/packages-lock.json", "Packages/vpm-manifest.json"] {
        let path = Path::new(name);
        let Some(bytes) = payload.read(path).map_err(|_| Reason::Package)? else { continue };
        if let Ok(mut doc) = serde_json::from_slice::<serde_json::Value>(templates::without_bom(&bytes)) {
            doc.sort_all_objects();
            let canonical = serde_json::to_vec(&doc).map_err(|_| Reason::Package)?;
            if canonical != bytes {
                payload.items.insert(path.into(), templates::SharedItem::Made(canonical));
            }
        }
    }
    Ok(payload)
}

pub fn read(root: &Path, cache: Option<&[Source]>, stop: Stop<'_>) -> Result<Vec<Source>> {
    read_named(root, cache, stop, &mut None, &mut Exclusions::default())
}
pub fn read_named(root: &Path, cache: Option<&[Source]>, stop: Stop<'_>, item: &mut Option<String>, excluded: &mut Exclusions) -> Result<Vec<Source>> {
    closed(root)?;
    let _packages = package_lock(root)?;
    let old: HashMap<_, _> = cache.unwrap_or_default().iter().map(|s| (s.entry.file.rel.as_str(), s)).collect();
    let sources = read_locked(root, |path| old.get(path).map(|s| (s.stamp.clone(), s.entry.file.hash, s.entry.exec)), stop, item, excluded)?;
    closed(root)?;
    Ok(sources)
}

/// The payload names a file by where it really is. What is in the project is named from `root` as it was given.
fn from_root(root: &Path) -> Result<impl Fn(PathBuf) -> PathBuf + '_> {
    let real = real(root)?;
    Ok(move |path: PathBuf| match path.strip_prefix(&real) {
        Ok(rest) => root.join(rest),
        Err(_) => path,
    })
}

/// Where a folder really is, as the payload writes it: without the `\\?\` Windows puts before a drive.
fn real(root: &Path) -> Result<PathBuf> {
    let path = root.canonicalize()?;
    #[cfg(windows)]
    if let Some(rest) = path.to_str().and_then(|p| p.strip_prefix(r"\\?\")).filter(|p| p.as_bytes().get(1) == Some(&b':')) {
        return Ok(rest.into());
    }
    Ok(path)
}

/// The receiver already owns the project's Unity lock. Probing that same lock
/// on Windows would report the receiver itself as an editor.
fn read_locked(
    root: &Path,
    mut get: impl FnMut(&str) -> Option<(Option<Stamp>, Id, bool)>,
    stop: Stop<'_>,
    item: &mut Option<String>,
    excluded: &mut Exclusions,
) -> Result<Vec<Source>> {
    let walk = || portable(root, stop);
    let mut payload = walk()?;
    *excluded = payload.excluded;
    if let Some(p) = payload.nowhere.first() {
        *item = rel(p).ok();
        return Err(Reason::Link);
    }
    if let Some(p) = payload.missing.first().map(|p| &p.0).or(payload.problems.first()).or(payload.absent.first()) {
        *item = Some(p.clone());
        return Err(Reason::Package);
    }
    let mut set = Vec::with_capacity(payload.items.len());
    use templates::SharedItem::*;
    let from_root = from_root(root)?;
    while let Some((path, what)) = payload.items.pop_first() {
        let (p, what) = (&path, &what);
        if stop() {
            return Err(Reason::Paused);
        }
        let r = rel(p).inspect_err(|_| *item = Some(p.to_string_lossy().into_owned()))?;
        if !name(&r) {
            *item = Some(r);
            return Err(Reason::Name);
        }
        let mut entry = Entry { file: FileRef { rel: r, size: 0, hash: [0; 32] }, dir: matches!(what, Dir), exec: false, readonly: false };
        let (path, st, made) = match what {
            Dir => (root.join(p), None, None),
            Made(b) => {
                entry.file.size = b.len() as u64;
                entry.file.hash = *blake3::hash(b).as_bytes();
                (PathBuf::new(), None, Some(b.clone()))
            }
            File(origin) => {
                let path = from_root(payload.source(origin));
                let st = stamp(&path)?;
                let was = get(&entry.file.rel);
                entry.file.hash = if let Some(c) = was.as_ref().filter(|c| st.time != 0 && c.0.as_ref() == Some(&st)) {
                    c.1
                } else {
                    let file = payload.open(origin)?;
                    let id = file.id()?;
                    if (id.volume, id.index, id.born) != st.id {
                        return Err(Reason::Changed);
                    }
                    fsx::hash_reader_stop(file, stop)?.ok_or(Reason::Paused)?
                };
                entry.file.size = st.len;
                entry.readonly = st.readonly;
                entry.exec = if cfg!(windows) { was.is_some_and(|s| s.2) } else { st.exec };
                (path, Some(st), None)
            }
        };
        let local = if made.is_some() { Some(fs::read(root.join(p))?) } else { None };
        set.push(Source { entry, path, stamp: st, made, local });
    }
    drop(get);
    drop(payload);
    let after = walk()?;
    if !after.absent.is_empty() || !after.nowhere.is_empty() || !after.missing.is_empty() || !after.problems.is_empty() || after.items.len() != set.len() {
        return Err(Reason::Changed);
    }
    for ((p, what), s) in after.items.iter().zip(&set) {
        if stop() {
            return Err(Reason::Paused);
        }
        if rel(p)? != s.entry.file.rel
            || !match what {
                File(o) => s.path == from_root(after.source(o)) && s.stamp.is_some(),
                Dir => s.entry.dir,
                Made(b) => Some(b) == s.made.as_ref() && s.local.as_deref() == Some(fs::read(root.join(p))?.as_slice()),
            }
        {
            return Err(Reason::Changed);
        }
        s.check()?;
    }
    drop(after);
    set.sort_unstable_by(|a, b| a.entry.file.rel.cmp(&b.entry.file.rel));
    validate(set.iter().map(|s| &s.entry), None).inspect_err(|e| {
        // The file to rename: the second of the two that Windows and a Mac take for one.
        if *e == Reason::Collision {
            let mut seen = HashSet::new();
            *item = set.iter().find(|s| !seen.insert(s.entry.file.rel.to_uppercase())).map(|s| s.entry.file.rel.clone());
        }
    })?;
    Ok(set)
}

/// Re-walk Duplicate's view under the lock, including all directory names.
/// Every removed/replaced file is also hashed at its journal move.
pub fn verify(root: &Path, cache: &[Source], stop: Stop<'_>) -> Result<()> {
    verify_tree(root, cache, stop, &mut Exclusions::default(), true)
}
pub fn verify_named(root: &Path, cache: &[Source], stop: Stop<'_>, excluded: &mut Exclusions) -> Result<()> {
    verify_tree(root, cache, stop, excluded, false)
}
fn verify_tree(root: &Path, cache: &[Source], stop: Stop<'_>, excluded: &mut Exclusions, _applying: bool) -> Result<()> {
    let payload = portable(root, stop)?;
    let from_root = from_root(root)?;
    *excluded = payload.excluded;
    if payload.items.len() != cache.len()
        || !payload.nowhere.is_empty()
        || !payload.problems.is_empty()
        || !payload.missing.is_empty()
        || !payload.absent.is_empty()
    {
        return Err(Reason::Changed);
    }
    let mut by_name: HashMap<_, _> = cache.iter().map(|s| (s.entry.file.rel.as_str(), s)).collect();
    use templates::SharedItem::*;
    for (p, item) in &payload.items {
        if stop() {
            return Err(Reason::Paused);
        }
        let s = by_name.remove(rel(p)?.as_str()).ok_or(Reason::Changed)?;
        match item {
            Dir if s.entry.dir && s.path == root.join(p) => (),
            File(o) if s.stamp.is_some() && s.path == from_root(payload.source(o)) => {
                if let Err(e) = s.check() {
                    // A change to Windows archive/hidden attributes alone
                    // advances ChangeTime. Re-hash before accepting the bytes.
                    // On a publishing scan, force a fresh cache stamp so
                    // subsequent range reads cannot get stuck on Changed.
                    #[cfg(windows)]
                    if _applying {
                        let current = stamp(&s.path)?;
                        if s.stamp.as_ref().is_some_and(|old| old.id == current.id)
                            && current.readonly == s.entry.readonly
                            && current.len == s.entry.file.size
                            && fsx::hash_file_stop(&s.path, stop)? == Some(s.entry.file.hash)
                            && current == stamp(&s.path)?
                        {
                            continue;
                        }
                    }
                    return Err(e);
                }
            }
            Made(b) if s.made.as_ref() == Some(b) && s.local.as_deref() == Some(fs::read(root.join(p))?.as_slice()) => (),
            _ => return Err(Reason::Changed),
        }
    }
    Ok(())
}

/// Reuse the just-verified entries for files outside a committed change.
/// The replacement files have already been hashed in staging and at rename.
/// Re-read those files against their final names before publishing them.
pub fn applied(root: &Path, cache: Vec<Source>, entries: Vec<Entry>, diff: &journal::Difference, stop: Stop<'_>) -> Result<Vec<Source>> {
    let mut before = cache.into_iter().enumerate().peekable();
    let mut removed = diff.removed.iter().copied().peekable();
    let mut incoming = diff.incoming.iter().copied().peekable();
    let mut result = Vec::with_capacity(entries.len());
    for (i, entry) in entries.into_iter().enumerate() {
        if stop() {
            return Err(Reason::Paused);
        }
        if incoming.next_if_eq(&i).is_some() {
            let (path, st) = if entry.dir {
                (root.join(&entry.file.rel), None)
            } else {
                let path = root.join(&entry.file.rel);
                let st = stamp(&path)?;
                if st.len != entry.file.size
                    || st.readonly != entry.readonly
                    || cfg!(unix) && st.exec != entry.exec
                    || fsx::hash_file_stop(&path, stop)?.ok_or(Reason::Paused)? != entry.file.hash
                    || stamp(&path)? != st
                {
                    return Err(Reason::Changed);
                }
                (path, Some(st))
            };
            result.push(Source { entry, path, stamp: st, made: None, local: None });
        } else {
            while before.peek().is_some_and(|(n, _)| removed.next_if_eq(n).is_some()) {
                before.next();
            }
            let (_, s) = before.next().ok_or(Reason::Changed)?;
            if s.entry != entry {
                return Err(Reason::Changed);
            }
            result.push(s);
        }
    }
    Ok(result)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Anchor {
    pub(crate) volume: String,
    created: Option<u128>,
    product: Option<String>,
}
pub fn persistent(path: &Path) -> Result<()> {
    let dir = path.ancestors().find(|p| p.is_dir()).ok_or(Reason::SpaceUnknown)?;
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        let p = std::ffi::CString::new(dir.as_os_str().as_bytes()).map_err(|_| Reason::Name)?;
        let mut info = std::mem::MaybeUninit::<libc::statfs>::uninit();
        // SAFETY: terminated path, full statfs output, read on success only.
        let name = unsafe {
            if libc::statfs(p.as_ptr(), info.as_mut_ptr()) != 0 {
                return Err(Reason::SpaceUnknown);
            }
            std::ffi::CStr::from_ptr(info.assume_init_ref().f_fstypename.as_ptr()).to_string_lossy()
        };
        if !matches!(&*name, "apfs" | "hfs") {
            return Err(Reason::UnsupportedVolume);
        }
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::*;
        let path = journal::wide(dir);
        let mut root = vec![0u16; path.len().max(260) + 2];
        let mut ty = [0u16; 64];
        // SAFETY: NUL terminated input, both output buffers have the given lengths.
        unsafe {
            if GetVolumePathNameW(path.as_ptr(), root.as_mut_ptr(), root.len() as u32) == 0
                || GetVolumeInformationW(
                    root.as_ptr(),
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    ty.as_mut_ptr(),
                    64,
                ) == 0
            {
                return Err(Reason::SpaceUnknown);
            }
        }
        let name = String::from_utf16_lossy(&ty[..ty.iter().position(|v| *v == 0).unwrap_or(64)]);
        if !matches!(name.as_str(), "NTFS" | "ReFS") {
            return Err(Reason::UnsupportedVolume);
        }
    }
    #[cfg(target_os = "linux")]
    if !keeps_files(linux_fs(dir).ok_or(Reason::SpaceUnknown)?.f_type as u32) {
        return Err(Reason::UnsupportedVolume);
    }
    volume(dir).map(|_| ()).ok_or(Reason::UnsupportedVolume)
}

pub fn anchor(path: &Path) -> Option<Anchor> {
    use std::io::Read;
    let settings = path.join("ProjectSettings/ProjectSettings.asset");
    if settings.ancestors().any(fsx::is_link) {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(settings).ok()?.take(65536).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let product = text.lines().find_map(|s| s.trim().strip_prefix("productGUID:")).map(|v| v.trim().to_owned());
    let created = path.metadata().ok()?.created().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some(Anchor { volume: volume(path)?, created: Some(created), product })
}
#[cfg(target_os = "macos")]
pub(crate) fn volume(path: &Path) -> Option<String> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: attrlist has integer fields, zero means no attributes.
    let mut attrs: libc::attrlist = unsafe { std::mem::zeroed() };
    attrs.bitmapcount = libc::ATTR_BIT_MAP_COUNT as _;
    attrs.volattr = libc::ATTR_VOL_INFO | libc::ATTR_VOL_UUID;
    let mut buf = [0u32; 5];
    // SAFETY: packed 32-bit length followed by a 16-byte volume UUID.
    if unsafe { libc::getattrlist(path.as_ptr(), std::ptr::addr_of_mut!(attrs).cast(), buf.as_mut_ptr().cast(), 20, 0) } != 0
        || buf[0] != 20
        || buf[1..] == [0; 4]
    {
        return None;
    }
    Some(format!("{:x?}", &buf[1..]))
}
#[cfg(windows)]
pub(crate) fn volume(path: &Path) -> Option<String> {
    use orbiters_projects::unity6::budget::{Disks, Room};
    Disks.of(path).map(|(key, _)| key)
}
/// The file system's own number, the same after a restart: the kernel's device number (`st_dev`) is given anew at each mount to Btrfs, and
/// to USB and NVMe disks in the order they were found, which would take a followed project for another one.
#[cfg(target_os = "linux")]
pub(crate) fn volume(path: &Path) -> Option<String> {
    use std::os::{fd::AsRawFd, unix::fs::MetadataExt};
    let about = linux_fs(path)?;
    // SAFETY: `fsid_t` is two 32-bit numbers, whose fields libc keeps to itself.
    let fsid: [u32; 2] = unsafe { std::mem::transmute(about.f_fsid) };
    let fsid = format!("{:08x}{:08x}", fsid[0], fsid[1]);
    // A Btrfs file system holds subvolumes, each with file numbers of its own: its UUID is not enough, and this is both.
    if about.f_type as u32 == BTRFS {
        return Some(fsid);
    }
    // FS_IOC_GETFSUUID (Linux 6.9): _IOR(0x15, 0, struct { u8 len; u8 uuid[16]; }).
    let mut uuid = [0u8; 17];
    let asked = fs::File::open(path).ok().is_some_and(|f| {
        // SAFETY: an open file, and as many bytes as the request's number says.
        unsafe { libc::ioctl(f.as_raw_fd(), 0x8011_1500u32 as _, uuid.as_mut_ptr()) == 0 }
    });
    if asked && uuid[0] == 16 && uuid[1..] != [0; 16] {
        return Some(uuid[1..].iter().map(|b| format!("{b:02x}")).collect());
    }
    // An older kernel: the same number, by its disk's name.
    let dev = path.metadata().ok()?.dev();
    let named = fs::read_dir("/dev/disk/by-uuid").ok().and_then(|dir| dir.flatten().find(|e| fs::metadata(e.path()).is_ok_and(|m| m.rdev() == dev)));
    if let Some(named) = named {
        return Some(named.file_name().to_string_lossy().replace('-', "").to_ascii_lowercase());
    }
    Some(if about.f_type as u32 == EXT { fsid } else { format!("device {dev}") })
}
#[cfg(target_os = "linux")]
const EXT: u32 = 0xEF53;
#[cfg(target_os = "linux")]
const BTRFS: u32 = 0x9123_683E;
/// The file systems that keep a file's number and its executable bit: ext2 to ext4, Btrfs, XFS, F2FS, ZFS, bcachefs; and memory's, for tests.
/// Not FAT, exFAT, NTFS, network folders or FUSE.
#[cfg(target_os = "linux")]
fn keeps_files(f_type: u32) -> bool {
    matches!(f_type, EXT | BTRFS | 0x5846_5342 | 0xF2F5_2010 | 0x2FC1_2FC1 | 0xCA45_1A4E | 0x0102_1994)
}
#[cfg(target_os = "linux")]
fn linux_fs(path: &Path) -> Option<libc::statfs> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut about = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: a terminated path and a whole statfs to fill, read on success only.
    unsafe { (libc::statfs(path.as_ptr(), about.as_mut_ptr()) == 0).then(|| about.assume_init()) }
}
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub(crate) fn volume(path: &Path) -> Option<String> {
    Some(owned::id_of(path).ok()?.volume.to_string())
}

#[cfg(all(test, target_os = "linux"))]
mod linux_tests {
    use super::*;

    /// A device number changes with the next start; what names the disk here must not be one.
    #[test]
    fn a_disk_is_known_by_its_own_number_and_one_without_file_numbers_is_refused() {
        use std::os::unix::fs::MetadataExt;
        let home = Path::new(env!("CARGO_MANIFEST_DIR"));
        let named = volume(home).unwrap();
        assert_ne!(named, home.metadata().unwrap().dev().to_string());
        assert!(!named.starts_with("device"), "{named}");
        assert_eq!(Some(named), volume(&home.join("src")));
        assert!(persistent(home).is_ok());
        // proc keeps no file: as FAT, exFAT or a network folder, nothing can follow there.
        assert_eq!(persistent(Path::new("/proc")), Err(Reason::UnsupportedVolume));
        for fat in [0x4D44, 0x2011_BAB0, 0x6573_5546, 0xFF53_4D42, 0x6969] {
            assert!(!keeps_files(fat));
        }
    }

    /// Only here can a project hold both: the person is told which one to rename.
    #[test]
    fn two_names_that_differ_only_by_case_are_refused_and_named() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("S");
        crate::tests::fixture(&p);
        fs::write(p.join("Assets/Same.mat"), "one").unwrap();
        fs::write(p.join("Assets/same.mat"), "two").unwrap();
        let mut item = None;
        assert_eq!(read_named(&p, None, &|| false, &mut item, &mut Exclusions::default()).err(), Some(Reason::Collision));
        assert_eq!(item.as_deref(), Some("Assets/same.mat"));
    }
}

/// Keep a single authenticated cache page during a large scan. The path
/// ordering of the portable manifest differs from the native folder order
/// around punctuation and decomposed names, so seek by page boundaries.
pub fn paged(root: &Path, store: &Store, folder: &Folder, stop: Stop<'_>, item: &mut Option<String>, excluded: &mut Exclusions) -> Result<Vec<Source>> {
    closed(root)?;
    let _packages = package_lock(root)?;
    let names = store.read::<Vec<String>>(&folder.cache).unwrap_or_default();
    let mut first = Vec::with_capacity(names.len());
    for name in &names {
        if stop() {
            return Err(Reason::Paused);
        }
        let Ok(page) = store.read::<Vec<Source>>(name) else {
            first.clear();
            break;
        };
        let Some(s) = page.first() else {
            first.clear();
            break;
        };
        first.push(s.entry.file.rel.clone());
    }
    let mut current = None;
    let mut page = Vec::<Source>::new();
    let sources = read_locked(
        root,
        |rel| {
            let n = first.partition_point(|p| p.as_str() <= rel).checked_sub(1)?;
            if current != Some(n) {
                page = store.read(&names[n]).ok()?;
                current = Some(n);
            }
            let s = &page[page.binary_search_by(|s| s.entry.file.rel.as_str().cmp(rel)).ok()?];
            Some((s.stamp.clone(), s.entry.file.hash, s.entry.exec))
        },
        stop,
        item,
        excluded,
    )?;
    closed(root)?;
    Ok(sources)
}
