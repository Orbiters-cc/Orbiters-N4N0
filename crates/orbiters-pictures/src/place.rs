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

/// `base`/`parts…`, each made if missing and checked: a real folder, not a link or a reparse point (a junction planted on
/// the way would send what follows elsewhere). `base` itself must be a folder that is not a link.
pub fn safe_dir(base: &Path, parts: &[&str]) -> io::Result<PathBuf> {
    std::fs::create_dir_all(base)?;
    if fsx::is_link(base) || !base.is_dir() {
        return Err(io::Error::other("the destination is a link"));
    }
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
    }
    Ok(at)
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

/// Publishes the finished file `src` (the app's) into `dir` (checked by [`safe_dir`]) under a free name made from `name`:
/// linked or copied into a name made new, never over one; `commit()` is asked right before (the account's fence). The
/// source is left where it is.
pub fn publish_file(src: &Path, dir: &Path, name: &str, commit: &dyn Fn() -> bool) -> io::Result<PathBuf> {
    for n in 1..10_000 {
        if !commit() {
            return Err(io::Error::other("no longer current"));
        }
        let to = dir.join(candidate(name, n));
        if std::fs::symlink_metadata(&to).is_ok() {
            continue;
        }
        match link_or_copy_new(src, &to) {
            Ok(()) => return Ok(to),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no free name"))
}

/// Publishes the staging folder's contents as a new folder in `dir` under a free name made from `name`: the name is claimed
/// by creating the folder (fails when it exists: nothing is ever replaced), then what the staging holds is moved in (same
/// volume: renames). `commit()` is asked right before the claim. On a failure the claimed folder (made by this call) goes and
/// the staging stays.
pub fn publish_dir(staging: &Staging, dir: &Path, name: &str, commit: &dyn Fn() -> bool) -> io::Result<PathBuf> {
    for n in 1..10_000 {
        if !commit() {
            return Err(io::Error::other("no longer current"));
        }
        let to = dir.join(candidate(name, n));
        match std::fs::create_dir(&to) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
        let moved = (|| -> io::Result<()> {
            for item in std::fs::read_dir(&staging.path)? {
                let item = item?;
                if item.file_name() == STAGING_MARK {
                    continue;
                }
                std::fs::rename(item.path(), to.join(item.file_name()))?;
            }
            Ok(())
        })();
        return match moved {
            Ok(()) => Ok(to),
            Err(e) => {
                let _ = std::fs::remove_dir_all(&to);
                Err(e)
            }
        };
    }
    Err(io::Error::other("no free name"))
}

const STAGING_MARK: &str = ".orbiters-staging";

/// A staging folder made for one transfer: `<parent>/.incoming/<random>`, created exclusively, its token in the store and
/// in a mark file inside; removed when dropped (it is the app's, made by this run).
pub struct Staging {
    pub path: PathBuf,
    token: String,
    db: Arc<Db>,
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
            return Ok(Staging { path, token, db: db.clone() });
        }
        Err(io::Error::other("no staging folder"))
    }

    /// Staging folders a crash left: removed when the store recorded them and their mark says the same token.
    pub fn clean_abandoned(db: &Db) -> usize {
        let rows: Vec<(Vec<u8>, Vec<u8>)> = db.lock().prepare("SELECT token, data FROM staging").and_then(|mut s| s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()).unwrap_or_default();
        let mut removed = 0;
        for (token, data) in rows {
            if let Some(path) = db.unseal("staging", &token, &data).and_then(|p| String::from_utf8(p).ok()).map(PathBuf::from) {
                let marked = std::fs::read(path.join(STAGING_MARK)).is_ok_and(|m| m == token);
                if marked && !fsx::is_link(&path) && std::fs::remove_dir_all(&path).is_ok() {
                    removed += 1;
                }
            }
            let _ = db.lock().execute("DELETE FROM staging WHERE token=?1", [token]);
        }
        removed
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let marked = std::fs::read(self.path.join(STAGING_MARK)).is_ok_and(|m| m == self.token.as_bytes());
        if marked && !fsx::is_link(&self.path) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
        let _ = self.db.lock().execute("DELETE FROM staging WHERE token=?1", [self.token.as_bytes()]);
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
        postcard::from_bytes(&self.db.unseal("copies", id, &data)?).ok()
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
        let data = self.db.seal("copies", &id, &postcard::to_stdvec(&c).map_err(io::Error::other)?);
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

    fn clock(&self) -> i64 {
        let conn = self.db.lock();
        let n: i64 = conn.query_row("SELECT COALESCE(MAX(seen),0)+1 FROM copies", [], |r| r.get(0)).unwrap_or(1);
        n
    }

    pub fn touch(&self, id: &Id) {
        let seen = self.clock();
        let _ = self.db.lock().execute("UPDATE copies SET seen=?2 WHERE id=?1", params![id.as_slice(), seen]);
    }

    /// The ids of the kept copies (what "keep a copy of everything" need not fetch).
    pub fn kept_ids(&self) -> std::collections::HashSet<Id> {
        let conn = self.db.lock();
        let rows: Vec<Vec<u8>> = conn.prepare("SELECT id FROM copies WHERE kept=1").and_then(|mut s| s.query_map([], |r| r.get(0))?.collect()).unwrap_or_default();
        rows.into_iter().filter_map(|v| <Id>::try_from(v.as_slice()).ok()).collect()
    }

    /// Every copy (for the window's list), one at a time.
    pub fn for_each(&self, f: &mut dyn FnMut(Copy)) {
        let ids: Vec<Vec<u8>> = self.db.lock().prepare("SELECT id FROM copies").and_then(|mut s| s.query_map([], |r| r.get(0))?.collect()).unwrap_or_default();
        for id in ids {
            if let Some(c) = <Id>::try_from(id.as_slice()).ok().and_then(|id| self.here(&id)) {
                f(c);
            }
        }
    }

    /// Copies opened and not kept (in the app's cache only), the least recently seen first, until those left are under
    /// `cap` bytes. A file is removed only when its bytes are still the picture's (its id): nothing else is ever deleted.
    /// What was removed.
    pub fn trim_cache(&self, cap: u64) -> Vec<PathBuf> {
        let rows: Vec<(Vec<u8>, i64)> = self
            .db
            .lock()
            .prepare("SELECT id, bytes FROM copies WHERE place=0 ORDER BY seen")
            .and_then(|mut s| s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
            .unwrap_or_default();
        let mut total: u64 = rows.iter().map(|r| r.1.max(0) as u64).sum();
        let mut removed = Vec::new();
        for (id, bytes) in rows {
            if total <= cap {
                break;
            }
            total = total.saturating_sub(bytes.max(0) as u64);
            let Ok(id) = <Id>::try_from(id.as_slice()) else { continue };
            let Some(c) = self.read(&id) else { continue };
            let _ = self.db.lock().execute("DELETE FROM copies WHERE id=?1", [id.as_slice()]);
            let ours = c.place == Place::Cache && c.entry.kind == Kind::Picture && !fsx::is_link(&c.path) && fsx::hash_file(&c.path).is_ok_and(|h| h == id);
            if ours && std::fs::remove_file(&c.path).is_ok() {
                removed.push(c.path);
            }
        }
        removed
    }
}

/// Thumbnails fetched from the other devices, in a folder of the app's named by the pictures' ids, under a byte cap.
pub struct Thumbs {
    db: Arc<Db>,
    dir: PathBuf,
    cap: u64,
}

impl Thumbs {
    pub fn new(db: Arc<Db>, dir: &Path, cap: u64) -> Thumbs {
        Thumbs { db, dir: dir.to_path_buf(), cap }
    }

    pub fn path(&self, id: &Id) -> PathBuf {
        self.dir.join(hex(id))
    }

    /// The thumbnail's file when it is here (seen now).
    pub fn get(&self, id: &Id) -> Option<PathBuf> {
        let path = self.path(id);
        let known = self.db.lock().query_row("SELECT 1 FROM thumbs WHERE id=?1", [id.as_slice()], |_| Ok(())).optional().ok().flatten().is_some();
        if !known || !path.is_file() {
            let _ = self.db.lock().execute("DELETE FROM thumbs WHERE id=?1", [id.as_slice()]);
            return None;
        }
        let conn = self.db.lock();
        let _ = conn.execute("UPDATE thumbs SET seen=(SELECT COALESCE(MAX(seen),0)+1 FROM thumbs) WHERE id=?1", [id.as_slice()]);
        Some(path)
    }

    /// A thumbnail just put at [`Thumbs::path`]; older ones go past the cap (only files of this folder named by an id).
    pub fn add(&self, id: Id) -> Vec<Id> {
        let size = std::fs::metadata(self.path(&id)).map_or(0, |m| m.len());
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

    pub fn bytes(&self) -> u64 {
        self.db.lock().query_row("SELECT COALESCE(SUM(size),0) FROM thumbs", [], |r| r.get::<_, i64>(0)).unwrap_or(0).max(0) as u64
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
        let to = publish_file(&src, &dest, "p.png", &|| true).unwrap();
        assert_eq!(to, dest.join("p (2).png"));
        assert_eq!(std::fs::read(dest.join("p.png")).unwrap(), b"the person's own");
        assert!(publish_file(&src, &dest, "q.png", &|| false).is_err(), "not current: nothing published");
        assert!(!dest.join("q.png").exists());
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
    fn a_capture_is_published_under_a_new_name_from_its_own_staging() {
        let dir = tempfile::tempdir().unwrap();
        let db = Arc::new(Db::in_memory(&[1; 32]));
        let dest = safe_dir(dir.path(), &["Laptop"]).unwrap();
        std::fs::create_dir_all(dest.join("session")).unwrap();
        std::fs::write(dest.join("session").join("mine.txt"), b"the person's").unwrap();
        let staging = Staging::new(&db, &dest).unwrap();
        std::fs::write(staging.path.join("manifest.json"), b"{}").unwrap();
        let done = publish_dir(&staging, &dest, "session", &|| true).unwrap();
        assert_eq!(done, dest.join("session (2)"));
        assert!(done.join("manifest.json").is_file() && !done.join(STAGING_MARK).exists());
        assert_eq!(std::fs::read(dest.join("session").join("mine.txt")).unwrap(), b"the person's");
        let path = staging.path.clone();
        drop(staging);
        assert!(!path.exists());
        // A crash leaves one: removed at the next start, and only it.
        let left = Staging::new(&db, &dest).unwrap();
        let left_path = left.path.clone();
        std::mem::forget(left);
        let stranger = dest.join(".incoming").join("someone-else");
        std::fs::create_dir_all(&stranger).unwrap();
        assert_eq!(Staging::clean_abandoned(&db), 1);
        assert!(!left_path.exists() && stranger.exists());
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
        let removed = copies.trim_cache(100);
        assert_eq!(removed, vec![dir.path().join("2.png")]);
        assert!(dir.path().join("0.png").exists(), "kept");
        assert!(p1.exists(), "replaced by the person: never deleted");
        assert!(dir.path().join("3.png").exists(), "seen last");
        std::fs::remove_file(dir.path().join("3.png")).unwrap();
        assert!(copies.here(&ids[3]).is_none(), "deleted by the person: forgotten");
        assert_eq!(copies.kept_ids().len(), 1);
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
}
