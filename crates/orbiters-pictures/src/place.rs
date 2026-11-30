//! Where what comes from the other devices lands here.
//!
//! - Originals: `<From my devices>/<device>/<its name>` (the desktop: `Documents/Orbiters/From my devices`), a free name
//!   always (`name (2).png`): never over a file, never in the person's own folders. [`Copies`] remembers each copy (by
//!   picture id) and whether the person chose "Keep on this device"; a copy opened and not kept is a cache that may go
//!   when copies not kept pass their cap, and only if it is still exactly as it was placed (never a file the person
//!   changed); 3D captures and kept copies are never removed by the app.
//! - Thumbnails: the link's blob folder (the app's own), under a byte cap, the least recently seen out first ([`Thumbs`]).

use crate::{fsx, hex, Entry, Id, Kind};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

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
pub fn file_name(name: &str, id: &Id) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned = device_folder(last);
    if cleaned == "Device" { format!("{}.png", &hex(id)[..16]) } else { cleaned }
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

/// Moves `src` (a finished file or folder of the app's) into `dir` under a free name made from `name`: a file is linked
/// or copied into a name made new (never over one) and its old name removed; a folder is renamed to a name nobody holds.
pub fn rename_to_free(src: &Path, dir: &Path, name: &str) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    if fsx::is_link(dir) {
        return Err(io::Error::other("the destination folder is a link"));
    }
    let is_dir = std::fs::symlink_metadata(src)?.is_dir();
    for n in 1..10_000 {
        let to = dir.join(candidate(name, n));
        if std::fs::symlink_metadata(&to).is_ok() {
            continue;
        }
        if is_dir {
            match std::fs::rename(src, &to) {
                Ok(()) => return Ok(to),
                Err(_) if std::fs::symlink_metadata(&to).is_ok() => continue,
                Err(e) => return Err(e),
            }
        }
        match link_or_copy_new(src, &to) {
            Ok(()) => {
                let _ = std::fs::remove_file(src);
                return Ok(to);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no free name"))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copy {
    pub path: PathBuf,
    pub kind: Kind,
    /// "Keep on this device": never removed by the app.
    pub kept: bool,
    pub len: u64,
    pub mtime: u128,
    /// When it was last opened or shown, by this ledger's own counter (no clock).
    pub seen: u64,
    /// What the other device's index said of it: the copy still shows when no device holds it any more.
    #[serde(default)]
    pub entry: Option<Entry>,
}

#[derive(Default, Serialize, Deserialize)]
struct CopiesSaved {
    v: u8,
    clock: u64,
    items: Vec<(Id, Copy)>,
}

/// The copies made here of other devices' pictures.
pub struct Copies {
    file: PathBuf,
    items: HashMap<Id, Copy>,
    clock: u64,
}

impl Copies {
    pub fn load(file: &Path) -> Copies {
        let saved: CopiesSaved = std::fs::read(file).ok().and_then(|b| postcard::from_bytes(&b).ok()).filter(|s: &CopiesSaved| s.v == 1).unwrap_or_default();
        Copies { file: file.to_path_buf(), items: saved.items.into_iter().collect(), clock: saved.clock }
    }

    pub fn save(&self) -> io::Result<()> {
        let saved = CopiesSaved { v: 1, clock: self.clock, items: self.items.iter().map(|(k, v)| (*k, v.clone())).collect() };
        fsx::write_atomic(&self.file, &postcard::to_stdvec(&saved).map_err(io::Error::other)?)
    }

    /// The copy of `id` here, if it is still there (one the person deleted or moved is forgotten).
    pub fn here(&mut self, id: &Id) -> Option<&Copy> {
        if self.items.get(id).is_some_and(|c| std::fs::symlink_metadata(&c.path).is_err()) {
            self.items.remove(id);
        }
        self.items.get(id)
    }

    /// Every copy the ledger holds (not checked against the disk).
    pub fn all(&self) -> impl Iterator<Item = (&Id, &Copy)> {
        self.items.iter()
    }

    pub fn add(&mut self, entry: &Entry, path: PathBuf, kept: bool) {
        let meta = std::fs::symlink_metadata(&path).ok();
        let (len, mtime) = meta.as_ref().map_or((0, 0), |m| (m.len(), fsx::mtime_ns(m)));
        self.clock += 1;
        let kept = kept || self.items.get(&entry.id).is_some_and(|c| c.kept);
        self.items.insert(entry.id, Copy { path, kind: entry.kind, kept, len, mtime, seen: self.clock, entry: Some(entry.clone()) });
    }

    /// "Keep on this device": whether there was a copy to keep.
    pub fn keep(&mut self, id: &Id) -> bool {
        match self.items.get_mut(id) {
            Some(c) => {
                c.kept = true;
                true
            }
            None => false,
        }
    }

    pub fn touch(&mut self, id: &Id) {
        self.clock += 1;
        if let Some(c) = self.items.get_mut(id) {
            c.seen = self.clock;
        }
    }

    /// Removes copies not kept (pictures only), the least recently seen first, until those left are under `cap` bytes; a
    /// file changed since it was placed is never removed (it is forgotten instead, and stays). What was removed.
    pub fn trim(&mut self, cap: u64) -> Vec<PathBuf> {
        let mut unkept: Vec<(Id, u64, u64)> = self.items.iter().filter(|(_, c)| !c.kept && c.kind == Kind::Picture).map(|(id, c)| (*id, c.len, c.seen)).collect();
        let mut total: u64 = unkept.iter().map(|u| u.1).sum();
        unkept.sort_by_key(|u| u.2);
        let mut removed = Vec::new();
        for (id, len, _) in unkept {
            if total <= cap {
                break;
            }
            total -= len;
            let Some(c) = self.items.remove(&id) else { continue };
            let same = std::fs::symlink_metadata(&c.path).is_ok_and(|m| m.is_file() && m.len() == c.len && fsx::mtime_ns(&m) == c.mtime);
            if same && std::fs::remove_file(&c.path).is_ok() {
                removed.push(c.path);
            }
        }
        removed
    }
}

#[derive(Default, Serialize, Deserialize)]
struct ThumbsSaved {
    v: u8,
    clock: u64,
    items: Vec<(Id, u64, u64)>,
}

/// Thumbnails fetched from the other devices, in the link's blob folder, under a byte cap.
pub struct Thumbs {
    dir: PathBuf,
    file: PathBuf,
    cap: u64,
    clock: u64,
    items: HashMap<Id, (u64, u64)>,
}

impl Thumbs {
    /// `dir`: where the link puts fetched blobs (`<dir>/<hash in hex>`); `file`: this ledger.
    pub fn load(dir: &Path, file: &Path, cap: u64) -> Thumbs {
        let saved: ThumbsSaved = std::fs::read(file).ok().and_then(|b| postcard::from_bytes(&b).ok()).filter(|s: &ThumbsSaved| s.v == 1).unwrap_or_default();
        Thumbs { dir: dir.to_path_buf(), file: file.to_path_buf(), cap, clock: saved.clock, items: saved.items.into_iter().map(|(h, s, seen)| (h, (s, seen))).collect() }
    }

    pub fn save(&self) -> io::Result<()> {
        let saved = ThumbsSaved { v: 1, clock: self.clock, items: self.items.iter().map(|(h, (s, seen))| (*h, *s, *seen)).collect() };
        fsx::write_atomic(&self.file, &postcard::to_stdvec(&saved).map_err(io::Error::other)?)
    }

    /// The thumbnail's file when it is here (seen now).
    pub fn get(&mut self, hash: &Id) -> Option<PathBuf> {
        let path = self.dir.join(hex(hash));
        if !self.items.contains_key(hash) || !path.is_file() {
            self.items.remove(hash);
            return None;
        }
        self.clock += 1;
        if let Some(t) = self.items.get_mut(hash) {
            t.1 = self.clock;
        }
        Some(path)
    }

    /// A thumbnail just fetched into the blob folder; older ones go past the cap. What was removed (hashes).
    pub fn add(&mut self, hash: Id) -> Vec<Id> {
        let size = std::fs::metadata(self.dir.join(hex(&hash))).map_or(0, |m| m.len());
        self.clock += 1;
        self.items.insert(hash, (size, self.clock));
        let mut total: u64 = self.items.values().map(|t| t.0).sum();
        let mut by_age: Vec<(Id, u64, u64)> = self.items.iter().map(|(h, (s, seen))| (*h, *s, *seen)).collect();
        by_age.sort_by_key(|t| t.2);
        let mut gone = Vec::new();
        for (h, s, _) in by_age {
            if total <= self.cap || h == hash {
                break;
            }
            total -= s;
            self.items.remove(&h);
            let _ = std::fs::remove_file(self.dir.join(hex(&h)));
            gone.push(h);
        }
        gone
    }

    pub fn bytes(&self) -> u64 {
        self.items.values().map(|t| t.0).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_names_make_safe_folders() {
        assert_eq!(device_folder("Alex's PC"), "Alex's PC");
        assert_eq!(device_folder("a/b\\c:d*?"), "a_b_c_d__");
        assert_eq!(device_folder("  "), "Device");
        assert_eq!(device_folder(".."), "Device");
        assert_eq!(device_folder("con"), "_con");
        assert_eq!(file_name("../../evil/VRChat_1.png", &[1; 32]), "VRChat_1.png");
    }

    #[test]
    fn a_copy_never_lands_over_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("dest");
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(dest.join("p.png"), b"the person's own").unwrap();
        let src = dir.path().join("blob");
        std::fs::write(&src, b"from the laptop").unwrap();
        let to = rename_to_free(&src, &dest, "p.png").unwrap();
        assert_eq!(to, dest.join("p (2).png"));
        assert_eq!(std::fs::read(dest.join("p.png")).unwrap(), b"the person's own");
        assert_eq!(std::fs::read(&to).unwrap(), b"from the laptop");
        assert!(!src.exists());
    }

    #[test]
    fn copies_not_kept_go_past_their_cap_and_a_changed_one_stays() {
        let dir = tempfile::tempdir().unwrap();
        let mut copies = Copies::load(&dir.path().join("copies.bin"));
        for n in 0..4u8 {
            let p = dir.path().join(format!("{n}.png"));
            std::fs::write(&p, vec![n; 100]).unwrap();
            let entry = Entry { id: [n; 32], ..crate::index::entry(1) };
            copies.add(&entry, p, n == 0);
        }
        // 1 was changed by the person since.
        std::fs::write(dir.path().join("1.png"), vec![7u8; 100 + 1]).unwrap();
        copies.touch(&[3; 32]);
        let removed = copies.trim(100);
        assert_eq!(removed, vec![dir.path().join("2.png")]);
        assert!(dir.path().join("0.png").exists(), "kept");
        assert!(dir.path().join("1.png").exists(), "changed by the person");
        assert!(dir.path().join("3.png").exists(), "seen last");
        copies.save().unwrap();
        let mut again = Copies::load(&dir.path().join("copies.bin"));
        assert!(again.here(&[3; 32]).is_some() && again.here(&[0; 32]).is_some_and(|c| c.kept));
        std::fs::remove_file(dir.path().join("3.png")).unwrap();
        assert!(again.here(&[3; 32]).is_none(), "deleted by the person: forgotten");
    }

    #[test]
    fn thumbnails_keep_under_their_cap_least_recently_seen_out_first() {
        let dir = tempfile::tempdir().unwrap();
        let mut thumbs = Thumbs::load(dir.path(), &dir.path().join("thumbs.bin"), 250);
        for n in 1..=3u8 {
            std::fs::write(dir.path().join(hex(&[n; 32])), vec![n; 100]).unwrap();
            let gone = thumbs.add([n; 32]);
            if n == 2 {
                assert!(thumbs.get(&[1; 32]).is_some()); // 1 seen again: 2 is now the oldest
            }
            if n == 3 {
                assert_eq!(gone, vec![[2; 32]]);
            }
        }
        assert!(thumbs.bytes() <= 250);
        assert!(!dir.path().join(hex(&[2; 32])).exists());
    }
}
