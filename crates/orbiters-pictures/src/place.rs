//! Where what comes from the other devices lands here (review round: B02, B03).
//!
//! - **Opened, not kept**: in the app's own cache (`<pictures>/opened/<id>.<ext>`), a cache the app may empty: a file there
//!   is removed only when its bytes are still the picture's (its BLAKE3 is its id), so nothing else is ever deleted.
//! - **Kept** ("Keep on this device", "Keep a copy of everything"): `<From my devices>/<device>/<its name>` (the desktop:
//!   `Documents/Orbiters/From my devices`), a free name always (`name (2).png`). **The app never deletes or overwrites
//!   anything in Documents**: a kept copy is the person's.
//! - Every folder on the way under the root is checked not to be a link or a reparse point before anything is written; a
//!   capture is put together in a staging folder made for that transfer alone (exclusive creation, its token recorded in the
//!   store), on the destination's own volume, and published by claiming a new folder name (never an existing one), under
//!   the caller's fence; a crash leaves only staging folders the store recorded, removed at the next start.
//! - Thumbnails: a folder of the app's, under a byte cap, the least recently seen out first ([`Thumbs`]).

use crate::db::{err, Db};
use crate::{fsx, hex, Entry, Id, Kind};
use rand_core::RngCore;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A folder name for a device's copies from its name: what Windows and macOS allow, never empty, at most 60 characters.
pub fn device_folder(name: &str) -> String {
    let cleaned: String = name.chars().map(|c| if c < ' ' || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    let trimmed = cleaned.trim().trim_end_matches('.').trim();
    let mut out: String = trimmed.chars().take(60).collect();
    if out.is_empty() || out == "." || out == ".." {
        out = "Device".into();
    }
    let upper = out.split('.').next().unwrap_or("").to_ascii_uppercase();
    if matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") || ((upper.starts_with("COM") || upper.starts_with("LPT")) && upper.len() == 4) {
        out.insert(0, '_');
    }
    out
}

/// A file name from another device's entry: only its last part, cleaned like a folder name.
pub fn file_name(name: &str, id: &Id, kind: Kind) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned = device_folder(last);
    match (cleaned.as_str(), kind) {
        (_, Kind::Video) if !cleaned.to_ascii_lowercase().ends_with(".mp4") => format!("{}.mp4", &hex(id)[..16]),
        ("Device", Kind::Picture) => format!("{}.png", &hex(id)[..16]),
        ("Device", Kind::Capture) => hex(id)[..16].to_string(),
        _ => cleaned,
    }
}

/// The `n`th candidate name: `name`, then `stem (2).ext`, `stem (3).ext`…
fn candidate(name: &str, n: u32) -> String {
    if n <= 1 {
        return name.to_string();
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{stem} ({n}).{ext}"),
        _ => format!("{name} ({n})"),
    }
}

/// A destination folder, checked once by [`safe_dir`] and HELD from then on (review H2 B02): what is published goes into that
/// very folder, whatever is done to the names on the way to it meanwhile. On Unix the folder is held open (reached component by
/// component without following a link) and publication is relative to it; on Windows every folder from `base` down is held open
/// without delete sharing, so none of them can be renamed, replaced or turned into a junction while it is held.
pub struct Dest {
    path: PathBuf,
    #[cfg(unix)]
    dir: std::fs::File,
    #[cfg(windows)]
    _chain: Vec<std::fs::File>,
}

impl std::ops::Deref for Dest {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for Dest {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

/// `base`/`parts…`, each made if missing and checked: a real folder, not a link or a reparse point (a junction planted on
/// the way would send what follows elsewhere). `base` itself must be a folder that is not a link. The result is held ([`Dest`]).
pub fn safe_dir(base: &Path, parts: &[&str]) -> io::Result<Dest> {
    std::fs::create_dir_all(base)?;
    if fsx::is_link(base) || !base.is_dir() {
        return Err(io::Error::other("the destination is a link"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        use std::os::unix::io::{AsRawFd as _, FromRawFd as _};
        let flags = libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        let mut dir = std::fs::OpenOptions::new().read(true).custom_flags(flags).open(base)?;
        let mut at = base.to_path_buf();
        for p in parts {
            let name = std::ffi::CString::new(Path::new(p).as_os_str().as_bytes()).map_err(|_| io::Error::other("a name with NUL"))?;
            // SAFETY: a valid folder descriptor and a NUL-terminated name.
            if unsafe { libc::mkdirat(dir.as_raw_fd(), name.as_ptr(), 0o755) } != 0 {
                let e = io::Error::last_os_error();
                if e.kind() != io::ErrorKind::AlreadyExists {
                    return Err(e);
                }
            }
            // SAFETY: as above; the descriptor returned is owned by the File below.
            let fd = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags | libc::O_RDONLY) };
            if fd < 0 {
                let e = io::Error::last_os_error();
                return Err(if e.raw_os_error() == Some(libc::ELOOP) || e.raw_os_error() == Some(libc::ENOTDIR) { io::Error::other("a link on the way to the destination") } else { e });
            }
            // SAFETY: just opened, owned by nothing else.
            dir = unsafe { std::fs::File::from_raw_fd(fd) };
            at.push(p);
        }
        Ok(Dest { path: at, dir })
    }
    #[cfg(not(unix))]
    {
        let mut chain = vec![hold(base)?];
        let mut at = base.to_path_buf();
        for p in parts {
            at.push(p);
            match std::fs::create_dir(&at) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
            if fsx::is_link(&at) || !std::fs::symlink_metadata(&at)?.is_dir() {
                return Err(io::Error::other("a link on the way to the destination"));
            }
            chain.push(hold(&at)?);
        }
        #[cfg(windows)]
        return Ok(Dest { path: at, _chain: chain });
        #[cfg(not(windows))]
        {
            drop(chain);
            Ok(Dest { path: at })
        }
    }
}

/// A folder held open so that it cannot be renamed, deleted or replaced while it is (no delete sharing), refused when it is a
/// reparse point (a junction or a link).
#[cfg(windows)]
fn hold(dir: &Path) -> io::Result<std::fs::File> {
    use std::os::windows::fs::{MetadataExt as _, OpenOptionsExt as _};
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_SHARE_READ: u32 = 1;
    const FILE_SHARE_WRITE: u32 = 2;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    let f = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(dir)?;
    let m = f.metadata()?;
    if !m.is_dir() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::other("a link on the way to the destination"));
    }
    Ok(f)
}

#[cfg(not(any(unix, windows)))]
fn hold(_dir: &Path) -> io::Result<()> {
    Ok(())
}

impl Dest {
    /// Its path (as it was when checked).
    pub fn as_path(&self) -> &Path {
        &self.path
    }

    /// A hard link of `src` as `name` in this very folder, only where nothing is (`AlreadyExists` otherwise).
    pub fn link_new(&self, src: &Path, name: &str) -> io::Result<()> {
        #[cfg(unix)]
        {
            let (s, n) = (cstr(src)?, cstr(Path::new(name))?);
            use std::os::unix::io::AsRawFd as _;
            // SAFETY: a NUL-terminated source path, this folder's descriptor and a NUL-terminated name.
            if unsafe { libc::linkat(libc::AT_FDCWD, s.as_ptr(), self.dir.as_raw_fd(), n.as_ptr(), 0) } == 0 {
                return Ok(());
            }
            Err(io::Error::last_os_error())
        }
        #[cfg(not(unix))]
        {
            std::fs::hard_link(src, self.path.join(name))
        }
    }

    /// Moves `src` (a file or a folder) to `name` in this very folder, only where nothing is (one system operation that refuses
    /// an existing name; no fallback).
    pub fn rename_new(&self, src: &Path, name: &str) -> io::Result<()> {
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "ios", target_os = "android"))]
        {
            use std::os::unix::io::AsRawFd as _;
            let (s, n) = (cstr(src)?, cstr(Path::new(name))?);
            // SAFETY: as below; Android through the system call (bionic's renameat2 only from API 30).
            #[cfg(target_os = "android")]
            let r = unsafe { libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, s.as_ptr(), self.dir.as_raw_fd(), n.as_ptr(), libc::RENAME_NOREPLACE) };
            #[cfg(target_os = "linux")]
            // SAFETY: a NUL-terminated source path, this folder's descriptor and a NUL-terminated name.
            let r = unsafe { libc::renameat2(libc::AT_FDCWD, s.as_ptr(), self.dir.as_raw_fd(), n.as_ptr(), libc::RENAME_NOREPLACE) };
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            // SAFETY: as above.
            let r = unsafe { libc::renameatx_np(libc::AT_FDCWD, s.as_ptr(), self.dir.as_raw_fd(), n.as_ptr(), libc::RENAME_EXCL) };
            if r == 0 {
                return Ok(());
            }
            Err(io::Error::last_os_error())
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "ios", target_os = "android")))]
        {
            fsx::rename_new(src, &self.path.join(name))
        }
    }
}

#[cfg(unix)]
fn cstr(p: &Path) -> io::Result<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt as _;
    std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(|_| io::Error::other("a path with NUL"))
}

/// Makes `dst` hold `src`'s bytes: a hard link where the disk allows, else a copy into a file made new. Never replaces
/// anything: `AlreadyExists` when `dst` is there.
pub fn link_or_copy_new(src: &Path, dst: &Path) -> io::Result<()> {
    match std::fs::hard_link(src, dst) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
        Err(_) => {
            let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(dst)?;
            let copied = io::copy(&mut std::fs::File::open(src)?, &mut out).and_then(|_| out.sync_all());
            if copied.is_err() {
                drop(out);
                let _ = std::fs::remove_file(dst);
            }
            copied
        }
    }
}

/// A complete video can move directly from the app's blob store. Never replace
/// a file, or fall back to a second copy of a recording on the same disk.
pub fn move_video(src: &Path, dir: &Dest, name: &str, id: &Id, stop: &dyn Fn() -> bool, commit: &dyn Fn() -> bool) -> io::Result<PathBuf> {
    if fsx::is_link(src) || fsx::hash_file_stop(src, stop)? != Some(*id) {
        return Err(io::Error::other("invalid video blob")); // i18n: not shown (diagnostic)
    }
    for n in 1..10_000 {
        let leaf = candidate(name, n);
        if stop() || !commit() {
            return Err(io::Error::other("no longer current")); // i18n: not shown (diagnostic)
        }
        match dir.rename_new(src, &leaf) {
            Ok(()) => return Ok(dir.join(leaf)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no free name")) // i18n: not shown (diagnostic)
}

/// Publishes `src` (a verified blob of the app's, or a copy in its cache) into `dir` (checked by [`safe_dir`]) under a free
/// name made from `name`, never a partial file under a final name (review B02): the complete file is first made in a
/// staging folder of its own on `dir`'s volume (a hard link, or a copy looking at `stop` every chunk), its bytes checked
/// against `id`, then `commit()` is asked (the account still current, the supplying device still a member) and the file
/// appears by one link to a new name, or where the disk has no links by one rename that the system refuses over an existing
/// name ([`fsx::rename_new`], review B02): nothing there is ever replaced. The staging folder goes whatever happens; the source
/// is left where it is.
#[allow(clippy::too_many_arguments)]
pub fn publish_file(db: &Arc<Db>, src: &Path, staging_parent: &Path, dir: &Dest, name: &str, id: &Id, stop: &dyn Fn() -> bool, commit: &dyn Fn() -> bool) -> io::Result<PathBuf> {
    let staging = Staging::new(db, staging_parent)?;
    let staged = staging.path.join("file");
    if std::fs::hard_link(src, &staged).is_err() && !fsx::copy_new_stop(src, &staged, stop)? {
        return Err(io::Error::other("stopped"));
    }
    if fsx::hash_file_stop(&staged, stop)? != Some(*id) {
        return Err(io::Error::other("not the picture's bytes"));
    }
    for n in 1..10_000 {
        if stop() || !commit() {
            return Err(io::Error::other("no longer current"));
        }
        let leaf = candidate(name, n);
        let to = dir.join(&leaf);
        if std::fs::symlink_metadata(&to).is_ok() {
            continue;
        }
        // Into the folder held since it was checked (review H2 B02), never over anything.
        match dir.link_new(&staged, &leaf) {
            Ok(()) => return Ok(to),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(_) => match dir.rename_new(&staged, &leaf) {
                Ok(()) => return Ok(to),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            },
        }
    }
    Err(io::Error::other("no free name"))
}

const STAGING_MARK: &str = ".orbiters-staging";
/// The staging table's key of a stage's recorded destination: this prefix and its token.
const PUBLISHED: &[u8] = b"published:";

fn published_key(token: &str) -> Vec<u8> {
    [PUBLISHED, token.as_bytes()].concat()
}

/// A staging folder made for one transfer: `<parent>/.incoming/<random>`, created exclusively, its token in the store and
/// in a mark file inside; removed when dropped (it is the app's, made by this run).
pub struct Staging {
    pub path: PathBuf,
    token: String,
    db: Arc<Db>,
    /// Its rows stay (the next start finishes what is left: review H2-R).
    keep_rows: bool,
}

impl Staging {
    pub fn new(db: &Arc<Db>, parent: &Path) -> io::Result<Staging> {
        let incoming = safe_dir(parent, &[".incoming"])?;
        for _ in 0..16 {
            let mut t = [0u8; 16];
            rand_core::OsRng.fill_bytes(&mut t);
            let token: String = t.iter().map(|b| format!("{b:02x}")).collect();
            let path = incoming.join(&token);
            match std::fs::create_dir(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
            std::fs::write(path.join(STAGING_MARK), token.as_bytes())?;
            let data = db.seal("staging", token.as_bytes(), path.to_string_lossy().as_bytes());
            db.lock().execute("INSERT OR REPLACE INTO staging(token, data) VALUES(?1, ?2)", params![token.as_bytes(), data]).map_err(err)?;
            return Ok(Staging { path, token, db: db.clone(), keep_rows: false });
        }
        Err(io::Error::other("no staging folder"))
    }

    /// Publishes this staging folder, complete, as a new folder of `dir` under a free name made from `name`: ONE rename of the
    /// whole folder (review B02/B07), `commit()` asked right before it; nothing of it is ever visible in `dir` before, and
    /// nothing in `dir` is ever removed (on a failure the staging folder is what goes, when this value is dropped).
    ///
    /// The rename refuses an existing name ([`fsx::rename_new`], review B02: an empty folder or a file put there meanwhile is
    /// never replaced). The folder keeps its mark through the rename, and where it is going is recorded first, so a crash at any
    /// point leaves either a marked stage (removed at the next start) or a published folder whose mark the next start removes.
    pub fn publish(mut self, dir: &Dest, name: &str, commit: &dyn Fn() -> bool) -> io::Result<PathBuf> {
        for n in 1..10_000 {
            let leaf = candidate(name, n);
            let to = dir.join(&leaf);
            if std::fs::symlink_metadata(&to).is_ok() {
                continue;
            }
            if !commit() {
                return Err(io::Error::other("no longer current"));
            }
            self.record_destination(&to)?;
            match dir.rename_new(&self.path, &leaf) {
                Ok(()) => {
                    // Published: its mark out of it, then nothing recorded. A mark that could not be removed keeps its rows: the next
                    // start removes it (review H2-R).
                    if std::fs::remove_file(to.join(STAGING_MARK)).is_ok() {
                        let _ = self.db.lock().execute("DELETE FROM staging WHERE token=?1", [published_key(&self.token)]);
                    } else {
                        self.keep_rows = true;
                    }
                    return Ok(to);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::other("no free name"))
    }

    /// Where this stage is about to be published, kept before the rename (its own row of the staging table).
    fn record_destination(&self, to: &Path) -> io::Result<()> {
        let key = published_key(&self.token);
        let data = self.db.seal("staging", &key, to.to_string_lossy().as_bytes());
        self.db.lock().execute("INSERT OR REPLACE INTO staging(token, data) VALUES(?1, ?2)", params![key, data]).map_err(err)?;
        Ok(())
    }

    /// What a crash left: a stage the store recorded and whose mark says the same token is removed; a stage already published
    /// (its recorded destination holds the mark) only loses its mark. A row is forgotten only once its folder is dealt with: a
    /// removal that failed is tried again at the next start.
    pub fn clean_abandoned(db: &Db) -> usize {
        let rows: Vec<(Vec<u8>, Vec<u8>)> = db.lock().prepare("SELECT token, data FROM staging").and_then(|mut s| s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()).unwrap_or_default();
        let path_of = |key: &[u8], data: &[u8]| db.unseal("staging", key, data).and_then(|p| String::from_utf8(p).ok()).map(PathBuf::from);
        let mut removed = 0;
        for (token, data) in &rows {
            if token.starts_with(PUBLISHED) {
                continue;
            }
            let dealt = match path_of(token, data) {
                Some(path) if std::fs::symlink_metadata(&path).is_ok() => {
                    let marked = std::fs::read(path.join(STAGING_MARK)).is_ok_and(|m| &m == token);
                    if marked && !fsx::is_link(&path) {
                        let ok = std::fs::remove_dir_all(&path).is_ok();
                        removed += usize::from(ok);
                        ok
                    } else {
                        true // not ours (its mark differs): never touched
                    }
                }
                // Gone: it may have been published just before the crash; its destination loses the mark.
                _ => {
                    let key = [PUBLISHED, token.as_slice()].concat();
                    if let Some(to) = rows.iter().find(|(k, _)| *k == key).and_then(|(k, d)| path_of(k, d)) {
                        if std::fs::read(to.join(STAGING_MARK)).is_ok_and(|m| &m == token) && !fsx::is_link(&to) {
                            let _ = std::fs::remove_file(to.join(STAGING_MARK));
                        }
                    }
                    true
                }
            };
            if dealt {
                let _ = db.lock().execute("DELETE FROM staging WHERE token=?1", [token]);
                let _ = db.lock().execute("DELETE FROM staging WHERE token=?1", [[PUBLISHED, token.as_slice()].concat()]);
            }
        }
        removed
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let marked = std::fs::read(self.path.join(STAGING_MARK)).is_ok_and(|m| m == self.token.as_bytes());
        // Its rows are forgotten only once it is dealt with: a stage that could not be removed is removed at the next start.
        let removed = !marked || fsx::is_link(&self.path) || std::fs::remove_dir_all(&self.path).is_ok();
        if removed && !self.keep_rows {
            let _ = self.db.lock().execute("DELETE FROM staging WHERE token=?1", [self.token.as_bytes()]);
            let _ = self.db.lock().execute("DELETE FROM staging WHERE token=?1", [published_key(&self.token)]);
        }
    }
}

/// Where a copy is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Place {
    /// The app's cache: opened, not kept.
    Cache,
    /// From my devices: kept, the person's.
    Kept,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copy {
    pub path: PathBuf,
    pub place: Place,
    /// What the other device's index said of it: the copy still shows when no device holds it any more.
    pub entry: Entry,
}

/// The copies made here of other devices' pictures (in the store, sealed).
pub struct Copies {
    db: Arc<Db>,
}

impl Copies {
    pub fn new(db: Arc<Db>) -> Copies {
        Copies { db }
    }

    fn read(&self, id: &Id) -> Option<Copy> {
        let data: Vec<u8> = self.db.lock().query_row("SELECT data FROM copies WHERE id=?1", [id.as_slice()], |r| r.get(0)).optional().ok().flatten()?;
        let plain = self.db.unseal("copies", id, &data)?;
        let (mut copy, tail) = postcard::take_from_bytes::<Copy>(&plain).ok()?;
        crate::wire::read_lengths(tail, [&mut copy.entry])?;
        Some(copy)
    }

    /// The copy of `id` here, if it is still there (one the person deleted or moved is forgotten).
    pub fn here(&self, id: &Id) -> Option<Copy> {
        let c = self.read(id)?;
        if std::fs::symlink_metadata(&c.path).is_err() {
            let _ = self.db.lock().execute("DELETE FROM copies WHERE id=?1", [id.as_slice()]);
            return None;
        }
        Some(c)
    }

    pub fn add(&self, entry: &Entry, path: PathBuf, place: Place) -> io::Result<()> {
        let id = entry.id;
        let c = Copy { path, place, entry: entry.clone() };
        let mut plain = postcard::to_stdvec(&c).map_err(io::Error::other)?;
        crate::wire::write_lengths(&mut plain, [entry]);
        let data = self.db.seal("copies", &id, &plain);
        let seen = self.clock();
        self.db
            .lock()
            .execute(
                "INSERT OR REPLACE INTO copies(id, kept, place, bytes, seen, data) VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
                params![id.as_slice(), (place == Place::Kept) as i64, (place == Place::Kept) as i64, entry.bytes.min(i64::MAX as u64) as i64, seen, data],
            )
            .map_err(err)?;
        Ok(())
    }

    /// Copies whose file is not where the ledger says are looked for where `to` says (a phone moves an app's whole folder
    /// when it updates the app): the ledger follows, the files are not touched. How many it followed.
    pub fn relocate(&self, to: &dyn Fn(&Copy) -> Option<PathBuf>) -> usize {
        let ids: Vec<Vec<u8>> = self.db.lock().prepare("SELECT id FROM copies").and_then(|mut s| s.query_map([], |r| r.get(0))?.collect()).unwrap_or_default();
        let mut moved = 0;
        for id in ids.iter().filter_map(|v| <Id>::try_from(v.as_slice()).ok()) {
            let Some(mut c) = self.read(&id).filter(|c| std::fs::symlink_metadata(&c.path).is_err()) else { continue };
            let Some(path) = to(&c).filter(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file())) else { continue };
            c.path = path;
            let Ok(mut plain) = postcard::to_stdvec(&c) else { continue };
            crate::wire::write_lengths(&mut plain, [&c.entry]);
            let data = self.db.seal("copies", &id, &plain);
            moved += self.db.lock().execute("UPDATE copies SET data=?2 WHERE id=?1", params![id.as_slice(), data]).unwrap_or(0);
        }
        moved
    }

    fn clock(&self) -> i64 {
        let conn = self.db.lock();
        let n: i64 = conn.query_row("SELECT COALESCE(MAX(seen),0)+1 FROM copies", [], |r| r.get(0)).unwrap_or(1);
        n
    }

    /// `id`'s copy seen now. Nothing written when there is no copy of it (most thumbnails seen have none: batch 1215, a
    /// write transaction and a clock read on every thumbnail in view before).
    pub fn touch(&self, id: &Id) {
        let conn = self.db.lock();
        let known = conn.prepare_cached("SELECT 1 FROM copies WHERE id=?1").and_then(|mut q| q.query_row([id.as_slice()], |_| Ok(())).optional()).ok().flatten().is_some();
        if known {
            let _ = conn.execute("UPDATE copies SET seen=(SELECT COALESCE(MAX(seen),0)+1 FROM copies) WHERE id=?1", [id.as_slice()]);
        }
    }

    /// The ids of the kept copies (what "keep a copy of everything" need not fetch).
    pub fn kept_ids(&self) -> std::collections::HashSet<Id> {
        let conn = self.db.lock();
        let rows: Vec<Vec<u8>> = conn.prepare("SELECT id FROM copies WHERE kept=1").and_then(|mut s| s.query_map([], |r| r.get(0))?.collect()).unwrap_or_default();
        rows.into_iter().filter_map(|v| <Id>::try_from(v.as_slice()).ok()).collect()
    }

    /// Every copy (for the window's list), one at a time.
    pub fn for_each(&self, f: &mut dyn FnMut(Copy)) {
        self.visit_until(&mut |copy| { f(copy); false });
    }

    /// Return as soon as the visitor has found its copy or cancelled a search.
    pub fn visit_until(&self, found: &mut dyn FnMut(Copy) -> bool) {
        let ids: Vec<Vec<u8>> = self.db.lock().prepare("SELECT id FROM copies").and_then(|mut s| s.query_map([], |r| r.get(0))?.collect()).unwrap_or_default();
        for id in ids {
            if let Some(c) = <Id>::try_from(id.as_slice()).ok().and_then(|id| self.here(&id)) {
                if found(c) { break; }
            }
        }
    }

    /// Copies opened and not kept (in the app's cache only), the least recently seen first (never `except`, the one just
    /// placed), until those left are under `cap` bytes. A file is removed only when its bytes are still the picture's, checked
    /// and deleted through one open handle (review B03); one that cannot be removed keeps its place in the ledger, and the
    /// bytes are counted from the disk, not from the ledger. What was removed.
    pub fn trim_cache(&self, cap: u64, except: &Id) -> Vec<PathBuf> {
        self.trim_cache_stop(cap, except, &|| false)
    }

    pub fn trim_cache_stop(&self, cap: u64, except: &Id, stop: &dyn Fn() -> bool) -> Vec<PathBuf> {
        self.trim_except(cap, &|id, _| id == except, stop)
    }

    /// Check again between reads in case a video opens during verification.
    pub fn trim_except(&self, cap: u64, protected: &dyn Fn(&Id, Kind) -> bool, stop: &dyn Fn() -> bool) -> Vec<PathBuf> {
        let rows: Vec<Vec<u8>> = self.db.lock().prepare("SELECT id FROM copies WHERE place=0 ORDER BY seen").and_then(|mut s| s.query_map([], |r| r.get(0))?.collect()).unwrap_or_default();
        let on_disk = |c: &Copy| std::fs::symlink_metadata(&c.path).map_or(0, |m| if m.is_file() { m.len() } else { 0 });
        // Each row read (unsealed) and its file looked at once (batch 1215: twice before, for the total then for the order).
        let copies: Vec<(Id, Copy, u64)> = rows
            .iter()
            .filter_map(|v| <Id>::try_from(v.as_slice()).ok())
            .filter_map(|id| self.read(&id).map(|c| (id, c)))
            .map(|(id, c)| {
                let size = on_disk(&c);
                (id, c, size)
            })
            .collect();
        let mut total: u64 = copies.iter().map(|c| c.2).sum();
        let mut removed = Vec::new();
        for (id, c, size) in copies {
            if total <= cap || stop() {
                break;
            }
            if protected(&id, c.entry.kind) {
                continue;
            }
            if c.place != Place::Cache || c.entry.kind == Kind::Capture {
                continue;
            }
            match fsx::delete_if_hash_stop(&c.path, &id, &|| stop() || protected(&id, c.entry.kind)) {
                Ok(true) => {
                    let _ = self.db.lock().execute("DELETE FROM copies WHERE id=?1", [id.as_slice()]);
                    total = total.saturating_sub(size);
                    removed.push(c.path);
                }
                // Not the picture's bytes any more (the person's now): forgotten, never deleted, no longer counted.
                Ok(false) => {
                    let _ = self.db.lock().execute("DELETE FROM copies WHERE id=?1", [id.as_slice()]);
                    total = total.saturating_sub(size);
                }
                // Could not be removed (held open): it stays in the ledger and in the count.
                Err(_) => {}
            }
        }
        removed
    }

    /// The bytes of the cache's copies as they are on the disk now.
    pub fn cache_bytes(&self) -> u64 {
        let rows: Vec<Vec<u8>> = self.db.lock().prepare("SELECT id FROM copies WHERE place=0").and_then(|mut s| s.query_map([], |r| r.get(0))?.collect()).unwrap_or_default();
        rows.iter().filter_map(|v| <Id>::try_from(v.as_slice()).ok()).filter_map(|id| self.read(&id)).map(|c| std::fs::symlink_metadata(&c.path).map_or(0, |m| m.len())).sum()
    }
}

/// Thumbnails fetched from the other devices, in a folder of the app's named by the pictures' ids, under a byte cap.
pub struct Thumbs {
    db: Arc<Db>,
    dir: PathBuf,
    cap: u64,
    /// Thumbnails seen since the ledger was last written, in the order they were seen ([`Thumbs::flush`]: one write for
    /// all of them, before anything is evicted, so the order the cap goes by is the same).
    seen: std::sync::Mutex<Vec<Id>>,
}

/// Seen thumbnails written at once past this many (a long scroll without a fetch).
const SEEN_BATCH: usize = 512;

impl Thumbs {
    pub fn new(db: Arc<Db>, dir: &Path, cap: u64) -> Thumbs {
        Thumbs { db, dir: dir.to_path_buf(), cap, seen: std::sync::Mutex::new(Vec::new()) }
    }

    /// The thumbnails seen since the last write marked seen now, in the order they were seen, in one transaction (batch
    /// 1215: one write transaction and a whole-table clock read for each before).
    pub fn flush(&self) {
        let seen = std::mem::take(&mut *self.seen.lock().unwrap_or_else(|p| p.into_inner()));
        if seen.is_empty() {
            return;
        }
        let mut conn = self.db.lock();
        let Ok(tx) = conn.transaction() else { return };
        let clock: i64 = tx.query_row("SELECT COALESCE(MAX(seen),0) FROM thumbs", [], |r| r.get(0)).unwrap_or(0);
        if let Ok(mut q) = tx.prepare_cached("UPDATE thumbs SET seen=?2 WHERE id=?1") {
            for (n, id) in seen.iter().enumerate() {
                let _ = q.execute(params![id.as_slice(), clock + 1 + n as i64]);
            }
        }
        let _ = tx.commit();
    }

    pub fn path(&self, id: &Id) -> PathBuf {
        self.dir.join(hex(id))
    }

    /// The thumbnail's file when it is here (seen now).
    pub fn get(&self, id: &Id) -> Option<PathBuf> {
        let path = self.path(id);
        let known = self.db.lock().prepare_cached("SELECT 1 FROM thumbs WHERE id=?1").and_then(|mut q| q.query_row([id.as_slice()], |_| Ok(())).optional()).ok().flatten().is_some();
        if !known {
            return None;
        }
        if !path.is_file() {
            let _ = self.db.lock().execute("DELETE FROM thumbs WHERE id=?1", [id.as_slice()]);
            return None;
        }
        // Marked seen with the next write ([`Thumbs::flush`]), not one write each.
        let mut seen = self.seen.lock().unwrap_or_else(|p| p.into_inner());
        seen.retain(|s| s != id);
        seen.push(*id);
        let full = seen.len() >= SEEN_BATCH;
        drop(seen);
        if full {
            self.flush();
        }
        Some(path)
    }

    /// A thumbnail just put at [`Thumbs::path`]; older ones go past the cap (only files of this folder named by an id).
    pub fn add(&self, id: Id) -> Vec<Id> {
        let size = std::fs::metadata(self.path(&id)).map_or(0, |m| m.len());
        self.flush(); // what was seen before it counts as seen before it
        let conn = self.db.lock();
        let _ = conn.execute("INSERT OR REPLACE INTO thumbs(id, size, seen) VALUES(?1, ?2, (SELECT COALESCE(MAX(seen),0)+1 FROM thumbs))", params![id.as_slice(), size as i64]);
        let rows: Vec<(Vec<u8>, i64)> = conn.prepare("SELECT id, size FROM thumbs ORDER BY seen").and_then(|mut s| s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()).unwrap_or_default();
        let mut total: u64 = rows.iter().map(|r| r.1.max(0) as u64).sum();
        let mut gone = Vec::new();
        for (h, s) in rows {
            if total <= self.cap {
                break;
            }
            let Ok(h) = <Id>::try_from(h.as_slice()) else { continue };
            if h == id {
                continue;
            }
            total = total.saturating_sub(s.max(0) as u64);
            let _ = conn.execute("DELETE FROM thumbs WHERE id=?1", [h.as_slice()]);
            let _ = std::fs::remove_file(self.path(&h));
            gone.push(h);
        }
        gone
    }

    /// Every thumbnail goes (the person asked for the space): only files of this folder the ledger names.
    pub fn clear(&self) {
        self.seen.lock().unwrap_or_else(|p| p.into_inner()).clear();
        let ids: Vec<Vec<u8>> = self.db.lock().prepare("SELECT id FROM thumbs").and_then(|mut s| s.query_map([], |r| r.get(0))?.collect()).unwrap_or_default();
        for id in ids.iter().filter_map(|v| <Id>::try_from(v.as_slice()).ok()) {
            let _ = std::fs::remove_file(self.path(&id));
        }
        let _ = self.db.lock().execute("DELETE FROM thumbs", []);
    }

    pub fn bytes(&self) -> u64 {
        self.db.lock().query_row("SELECT COALESCE(SUM(size),0) FROM thumbs", [], |r| r.get::<_, i64>(0)).unwrap_or(0).max(0) as u64
    }
}

impl Drop for Thumbs {
    fn drop(&mut self) {
        self.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::entry;

    #[test]
    fn device_names_make_safe_folders() {
        assert_eq!(device_folder("Alex's PC"), "Alex's PC");
        assert_eq!(device_folder("a/b\\c:d*?"), "a_b_c_d__");
        assert_eq!(device_folder("  "), "Device");
        assert_eq!(device_folder(".."), "Device");
        assert_eq!(device_folder("con"), "_con");
        assert_eq!(file_name("../../evil/VRChat_1.png", &[1; 32], Kind::Picture), "VRChat_1.png");
    }

    #[test]
    fn a_copy_never_lands_over_a_file_and_a_link_on_the_way_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let dest = safe_dir(dir.path(), &["From my devices", "Laptop"]).unwrap();
        std::fs::write(dest.join("p.png"), b"the person's own").unwrap();
        let src = dir.path().join("blob");
        std::fs::write(&src, b"from the laptop").unwrap();
        let id = fsx::hash_file(&src).unwrap();
        let db = Arc::new(Db::in_memory(&[1; 32]));
        let root = dir.path().join("From my devices");
        let to = publish_file(&db, &src, &root, &dest, "p.png", &id, &|| false, &|| true).unwrap();
        assert_eq!(to, dest.join("p (2).png"));
        assert_eq!(std::fs::read(dest.join("p.png")).unwrap(), b"the person's own");
        assert!(publish_file(&db, &src, &root, &dest, "q.png", &id, &|| false, &|| false).is_err(), "not current: nothing published");
        assert!(!dest.join("q.png").exists());
        assert!(publish_file(&db, &src, &root, &dest, "r.png", &[9; 32], &|| false, &|| true).is_err(), "other bytes: nothing published");
        assert!(!dest.join("r.png").exists());
        assert!(std::fs::read_dir(root.join(".incoming")).unwrap().next().is_none(), "its staging went each time");
        #[cfg(windows)]
        {
            // A junction where the device's folder goes: refused, nothing written through it.
            let elsewhere = dir.path().join("elsewhere");
            std::fs::create_dir_all(&elsewhere).unwrap();
            let base = safe_dir(dir.path(), &["From my devices"]).unwrap();
            let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(base.join("Desk")).arg(&elsewhere).output().unwrap();
            assert!(made.status.success());
            assert!(safe_dir(dir.path(), &["From my devices", "Desk"]).is_err());
        }
    }

    #[test]
    fn the_ledger_follows_a_folder_the_system_moved() {
        let dir = tempfile::tempdir().unwrap();
        let (old, new) = (dir.path().join("old"), dir.path().join("new"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("clip.mp4"), b"bytes").unwrap();
        let copies = Copies::new(Arc::new(Db::in_memory(&[4; 32])));
        let mut entry = Entry { id: *blake3::hash(b"bytes").as_bytes(), kind: Kind::Video, name: "clip.mp4".into(), taken: 1, world_id: String::new(), world_name: String::new(), instance: None, people: vec![], bytes: 5, dims: None, thumb: None, duration_s: 42 };
        copies.add(&entry, old.join("clip.mp4"), Place::Kept).unwrap();
        assert_eq!(copies.relocate(&|c| Some(new.join(c.path.file_name()?))), 0, "it is where the ledger says");
        std::fs::rename(&old, &new).unwrap();
        entry.id[0] ^= 1;
        copies.add(&entry, old.join("gone.mp4"), Place::Kept).unwrap();
        assert_eq!(copies.relocate(&|c| Some(new.join(c.path.file_name()?))), 1);
        entry.id[0] ^= 1;
        let here = copies.here(&entry.id).unwrap();
        assert_eq!((here.path, here.place, here.entry.duration_s), (new.join("clip.mp4"), Place::Kept, 42));
        entry.id[0] ^= 1;
        assert!(copies.here(&entry.id).is_none(), "a file that is nowhere is forgotten as before");
    }

    #[test]
    fn a_capture_is_published_under_a_new_name_from_its_own_staging() {
        let dir = tempfile::tempdir().unwrap();
        let db = Arc::new(Db::in_memory(&[1; 32]));
        let dest = safe_dir(dir.path(), &["Laptop"]).unwrap();
        std::fs::create_dir_all(dest.join("session")).unwrap();
        std::fs::write(dest.join("session").join("mine.txt"), b"the person's").unwrap();
        // B02/B07: not current at the last look: nothing appears in the destination, nothing there is touched, and the
        // staging copy (the app's) is what goes.
        let refused = Staging::new(&db, &dest).unwrap();
        std::fs::create_dir_all(refused.path.join("frames")).unwrap();
        std::fs::write(refused.path.join("frames").join("1.qoi"), b"x").unwrap();
        let refused_path = refused.path.clone();
        assert!(refused.publish(&dest, "session", &|| false).is_err());
        assert!(!refused_path.exists(), "the staging copy went");
        let names: Vec<String> = std::fs::read_dir(&dest).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names.iter().filter(|n| !n.starts_with('.')).count(), 1, "only the person's folder: {names:?}");
        let staging = Staging::new(&db, &dest).unwrap();
        std::fs::write(staging.path.join("manifest.json"), b"{}").unwrap();
        let path = staging.path.clone();
        let done = staging.publish(&dest, "session", &|| true).unwrap();
        assert_eq!(done, dest.join("session (2)"));
        assert!(done.join("manifest.json").is_file() && !done.join(STAGING_MARK).exists());
        assert_eq!(std::fs::read(dest.join("session").join("mine.txt")).unwrap(), b"the person's");
        assert!(!path.exists(), "one rename: the staging folder is the published one");
        // A crash leaves one: removed at the next start, and only it.
        let left = Staging::new(&db, &dest).unwrap();
        let left_path = left.path.clone();
        std::mem::forget(left);
        let stranger = dest.join(".incoming").join("someone-else");
        std::fs::create_dir_all(&stranger).unwrap();
        assert_eq!(Staging::clean_abandoned(&db), 1);
        assert!(!left_path.exists() && stranger.exists());
    }

    /// Review B02: the one publishing rename refuses a name that appeared after the free-name check (a file or an empty folder
    /// a sync client made there): it is never replaced, the next free name is taken. And a crash between the rename and the
    /// removal of the stage's mark is finished at the next start (the mark goes, the folder stays).
    #[test]
    fn a_name_that_appears_at_the_last_moment_is_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        // The primitive: a file and an empty folder in the way, for a file and for a folder.
        std::fs::write(dir.path().join("a"), b"moving").unwrap();
        std::fs::write(dir.path().join("b"), b"the person's").unwrap();
        assert_eq!(fsx::rename_new(&dir.path().join("a"), &dir.path().join("b")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(dir.path().join("b")).unwrap(), b"the person's");
        std::fs::create_dir(dir.path().join("d")).unwrap();
        std::fs::create_dir(dir.path().join("e")).unwrap();
        assert_eq!(fsx::rename_new(&dir.path().join("d"), &dir.path().join("e")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert!(dir.path().join("d").is_dir() && dir.path().join("e").is_dir());
        fsx::rename_new(&dir.path().join("a"), &dir.path().join("c")).unwrap();
        assert_eq!(std::fs::read(dir.path().join("c")).unwrap(), b"moving");
        // A capture's publication: the empty folder appears between the check and the rename (`commit` runs right there).
        let db = Arc::new(Db::in_memory(&[1; 32]));
        let dest = safe_dir(dir.path(), &["Laptop"]).unwrap();
        let staging = Staging::new(&db, &dest).unwrap();
        std::fs::write(staging.path.join("manifest.json"), b"{}").unwrap();
        let raced = dest.join("session");
        let done = staging.publish(&dest, "session", &|| {
            let _ = std::fs::create_dir(&raced);
            true
        }).unwrap();
        assert_eq!(done, dest.join("session (2)"));
        assert!(raced.is_dir() && std::fs::read_dir(&raced).unwrap().next().is_none(), "the folder that appeared stays as it was");
        assert!(done.join("manifest.json").is_file() && !done.join(STAGING_MARK).exists());
        // A crash right after the rename: the published folder still holds the mark and the rows are there.
        let crashed = Staging::new(&db, &dest).unwrap();
        std::fs::write(crashed.path.join("manifest.json"), b"{}").unwrap();
        let to = dest.join("crashed");
        crashed.record_destination(&to).unwrap();
        fsx::rename_new(&crashed.path, &to).unwrap();
        std::mem::forget(crashed);
        assert!(to.join(STAGING_MARK).exists());
        assert_eq!(Staging::clean_abandoned(&db), 0, "nothing removed");
        assert!(to.join("manifest.json").is_file() && !to.join(STAGING_MARK).exists(), "published, its mark gone");
        assert_eq!(db.lock().query_row("SELECT COUNT(*) FROM staging", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }

    /// Review H2 B02: the destination folder checked by `safe_dir` is the one published into, whatever happens to the names on
    /// the way to it meanwhile. Unix: a folder on the way renamed and a link to a shared folder put in its place — the picture
    /// still lands in the checked folder, nothing in the shared one. Windows: the folders on the way cannot be renamed while
    /// the destination is held.
    #[test]
    fn a_destination_replaced_on_the_way_never_receives_the_picture() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("blob");
        std::fs::write(&src, b"a private picture").unwrap();
        let id = fsx::hash_file(&src).unwrap();
        let db = Arc::new(Db::in_memory(&[1; 32]));
        let base = dir.path().join("Documents");
        let dest = safe_dir(&base, &["From my devices", "Laptop"]).unwrap();
        let root = dir.path().join("staging");
        std::fs::create_dir_all(&root).unwrap();
        #[cfg(unix)]
        {
            let shared = dir.path().join("shared");
            std::fs::create_dir_all(shared.join("Laptop")).unwrap();
            std::fs::rename(base.join("From my devices"), base.join("moved")).unwrap();
            std::os::unix::fs::symlink(&shared, base.join("From my devices")).unwrap();
            publish_file(&db, &src, &root, &dest, "p.png", &id, &|| false, &|| true).unwrap();
            assert!(std::fs::read_dir(shared.join("Laptop")).unwrap().next().is_none(), "nothing in the substituted folder");
            assert_eq!(std::fs::read(base.join("moved").join("Laptop").join("p.png")).unwrap(), b"a private picture", "in the folder checked");
        }
        #[cfg(windows)]
        {
            assert!(std::fs::rename(base.join("From my devices"), base.join("moved")).is_err(), "held: not renamed");
            publish_file(&db, &src, &root, &dest, "p.png", &id, &|| false, &|| true).unwrap();
            assert!(base.join("From my devices").join("Laptop").join("p.png").is_file());
            drop(dest);
            std::fs::rename(base.join("From my devices"), base.join("moved")).unwrap();
        }
    }

    #[test]
    fn all_opened_videos_survive_later_downloads_until_restart() {
        let dir = tempfile::tempdir().unwrap();
        let copies = Copies::new(Arc::new(Db::in_memory(&[1; 32])));
        let mut ids = Vec::new();
        for n in 0..3 {
            let path=dir.path().join(format!("{n}.mp4"));
            std::fs::write(&path,[n]).unwrap();
            let id=fsx::hash_file(&path).unwrap();
            copies.add(&Entry { id,kind:Kind::Video,bytes:1,..entry(1) },path,Place::Cache).unwrap();
            ids.push(id);
        }
        let removed=copies.trim_except(0,&|id,kind| kind==Kind::Video && ids[..2].contains(id),&||false);
        assert_eq!(removed,[dir.path().join("2.mp4")]);
        assert!(ids[..2].iter().all(|id| copies.here(id).is_some()));
        assert_eq!(copies.trim_cache(0,&[0;32]).len(),2);
    }

    #[test]
    fn paused_cache_cleanup_keeps_the_file_and_its_ledger_entry() {
        let dir = tempfile::tempdir().unwrap();
        let copies = Copies::new(Arc::new(Db::in_memory(&[1; 32])));
        let path = dir.path().join("clip.mp4");
        std::fs::write(&path, vec![7; 2 << 20]).unwrap();
        let id = fsx::hash_file(&path).unwrap();
        copies.add(&Entry { id, kind: Kind::Video, bytes: 2 << 20, ..entry(1) }, path.clone(), Place::Cache).unwrap();
        let checks = std::cell::Cell::new(0);
        assert!(copies.trim_cache_stop(0, &[0; 32], &|| {
            checks.set(checks.get() + 1);
            checks.get() > 2
        }).is_empty());
        assert!(checks.get() > 2 && copies.here(&id).is_some());
        assert_eq!(copies.trim_cache(0, &[0; 32]), [path]);
    }

    /// B03: an opened copy the person replaced (same length, same time) is never deleted: only bytes that are still the
    /// picture's go, and nothing kept ever does.
    #[test]
    fn only_the_app_s_unchanged_cache_copies_are_ever_removed() {
        let dir = tempfile::tempdir().unwrap();
        let copies = Copies::new(Arc::new(Db::in_memory(&[1; 32])));
        let mut ids = Vec::new();
        for n in 0..4u8 {
            let p = dir.path().join(format!("{n}.png"));
            std::fs::write(&p, vec![n; 100]).unwrap();
            let id = fsx::hash_file(&p).unwrap();
            let entry = Entry { id, bytes: 100, ..entry(1) };
            copies.add(&entry, p, if n == 0 { Place::Kept } else { Place::Cache }).unwrap();
            ids.push(id);
        }
        // 1 replaced by the person with other bytes of the same length (and its time put back).
        let p1 = dir.path().join("1.png");
        let t = std::fs::metadata(&p1).unwrap().modified().unwrap();
        std::fs::write(&p1, vec![9u8; 100]).unwrap();
        std::fs::File::options().write(true).open(&p1).unwrap().set_modified(t).unwrap();
        copies.touch(&ids[3]);
        let removed = copies.trim_cache(100, &[0xEE; 32]);
        assert_eq!(removed, vec![dir.path().join("2.png")]);
        assert!(dir.path().join("0.png").exists(), "kept");
        assert!(p1.exists(), "replaced by the person: never deleted");
        assert!(dir.path().join("3.png").exists(), "seen last");
        std::fs::remove_file(dir.path().join("3.png")).unwrap();
        assert!(copies.here(&ids[3]).is_none(), "deleted by the person: forgotten");
        assert_eq!(copies.kept_ids().len(), 1);
    }

    /// B03: a cache copy that cannot be removed (held open by another program) keeps its place in the ledger and its bytes
    /// count; the one just placed is never evicted.
    #[cfg(windows)]
    #[test]
    fn a_copy_that_cannot_be_removed_stays_counted() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let copies = Copies::new(Arc::new(Db::in_memory(&[1; 32])));
        let mut ids = Vec::new();
        for n in 0..2u8 {
            let p = dir.path().join(format!("{n}.png"));
            std::fs::write(&p, vec![n; 100]).unwrap();
            let id = fsx::hash_file(&p).unwrap();
            copies.add(&Entry { id, bytes: 100, ..entry(1) }, p, Place::Cache).unwrap();
            ids.push(id);
        }
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(dir.path().join("0.png")).unwrap();
        assert!(copies.trim_cache(0, &ids[1]).is_empty(), "held open: not removed; the one just placed: never");
        assert!(copies.here(&ids[0]).is_some(), "still in the ledger");
        assert_eq!(copies.cache_bytes(), 200, "counted from the disk");
        drop(held);
        assert_eq!(copies.trim_cache(0, &ids[1]), vec![dir.path().join("0.png")]);
    }

    #[test]
    fn thumbnails_keep_under_their_cap_least_recently_seen_out_first() {
        let dir = tempfile::tempdir().unwrap();
        let thumbs = Thumbs::new(Arc::new(Db::in_memory(&[1; 32])), dir.path(), 250);
        for n in 1..=3u8 {
            std::fs::write(thumbs.path(&[n; 32]), vec![n; 100]).unwrap();
            let gone = thumbs.add([n; 32]);
            if n == 2 {
                assert!(thumbs.get(&[1; 32]).is_some());
            }
            if n == 3 {
                assert_eq!(gone, vec![[2; 32]]);
            }
        }
        assert!(thumbs.bytes() <= 250);
        assert!(!thumbs.path(&[2; 32]).exists());
    }

    fn plan(db: &Db, sql: &str) -> String {
        let conn = db.lock();
        let mut q = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let rows: Vec<String> = q.query_map([], |r| r.get::<_, String>(3)).unwrap().flatten().collect();
        rows.join(" | ")
    }

    /// Batch 1215: the caches' clocks and their eviction order are read from an index (a scan of the whole table on every
    /// thumbnail in view before: 40,034 SQLite instructions for 10,000 thumbnails, 50 now).
    #[test]
    fn the_caches_clocks_are_read_from_an_index() {
        let db = Db::in_memory(&[1; 32]);
        for (sql, index) in [
            ("SELECT COALESCE(MAX(seen),0)+1 FROM copies", "copies_seen"),
            ("SELECT COALESCE(MAX(seen),0) FROM thumbs", "thumbs_seen"),
            ("SELECT id, size FROM thumbs ORDER BY seen", "thumbs_seen"),
            ("SELECT id FROM copies WHERE place=0 ORDER BY seen", "copies_seen"),
        ] {
            let p = plan(&db, sql);
            assert!(p.contains(index) && !p.contains("TEMP B-TREE"), "{sql}: {p}");
        }
    }

    /// Batch 1215: a thumbnail seen is marked with the round's one write ([`Thumbs::flush`], or the next fetch's), never
    /// one write each, and the cap still evicts in the order they were seen; a picture without a copy here writes nothing.
    #[test]
    fn thumbnails_seen_are_written_together_in_the_order_they_were_seen() {
        let dir = tempfile::tempdir().unwrap();
        let db = Arc::new(Db::in_memory(&[1; 32]));
        let thumbs = Thumbs::new(db.clone(), dir.path(), 350);
        let seen_of = |n: u8| db.lock().query_row("SELECT seen FROM thumbs WHERE id=?1", [[n; 32].as_slice()], |r| r.get::<_, i64>(0)).unwrap();
        for n in 1..=3u8 {
            std::fs::write(thumbs.path(&[n; 32]), vec![n; 100]).unwrap();
            assert!(thumbs.add([n; 32]).is_empty());
        }
        let before = seen_of(1);
        assert!(thumbs.get(&[1; 32]).is_some() && thumbs.get(&[3; 32]).is_some() && thumbs.get(&[2; 32]).is_some() && thumbs.get(&[1; 32]).is_some());
        assert_eq!(seen_of(1), before, "nothing written by a hit");
        assert!(thumbs.get(&[9; 32]).is_none(), "not here");
        // The next fetch writes the hits first: seen 3, 2, then 1 (seen again last), then 4; the cap takes 3.
        std::fs::write(thumbs.path(&[4; 32]), vec![4; 100]).unwrap();
        assert_eq!(thumbs.add([4; 32]), vec![[3; 32]]);
        assert!(seen_of(2) < seen_of(1) && seen_of(1) < seen_of(4));
        assert!(thumbs.get(&[2; 32]).is_some());
        thumbs.flush();
        assert!(seen_of(2) > seen_of(4), "flushed on its own");
        // Copies: a touch of a picture without a copy here changes nothing.
        let copies = Copies::new(db.clone());
        copies.touch(&[2; 32]);
        assert_eq!(db.lock().query_row("SELECT COUNT(*) FROM copies", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }

    #[test]
    fn a_video_moves_only_after_the_fence_and_never_replaces_a_local_file() {
        let root = tempfile::tempdir().unwrap();
        let dest = safe_dir(root.path(), &["opened"]).unwrap();
        let src = root.path().join("blob");
        std::fs::write(&src, b"recording").unwrap();
        let id = fsx::hash_file(&src).unwrap();
        let existing = dest.join("song.mp4");
        std::fs::write(&existing, b"mine").unwrap();
        assert!(move_video(&src, &dest, "song.mp4", &id, &|| false, &|| false).is_err());
        assert!(src.exists());
        let to = move_video(&src, &dest, "song.mp4", &id, &|| false, &|| true).unwrap();
        assert!(!src.exists());
        assert_eq!(std::fs::read(existing).unwrap(), b"mine");
        assert_eq!(std::fs::read(to).unwrap(), b"recording");
    }
}
