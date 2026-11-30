//! A 3D capture (a folder of many files) moves as one unit, and its id covers all of it (review B06): the holder lists every
//! file with its size and BLAKE3 hash in a canonical manifest (sorted, no duplicate, nothing outside the folder), and the
//! capture's id is the purpose-labelled BLAKE3 of that manifest. A capture whose files change (a reconstruction adds its
//! result) is another capture with another id; one with the same recording but different frames too. The receiver checks
//! the manifest against the id it asked for, then every file's size and hash, then the capture's own format, before any of
//! it is published ([`crate::place`]).
//!
//! The scan hashes a capture's files once (the hash cache keys each file by its size and change time).

use crate::{fsx, Id};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

/// The file every capture has (its recording's description).
pub const MANIFEST_FILE: &str = "manifest.json";
pub const MAX_FILES: usize = 50_000;
pub const MAX_BYTES: u64 = 64 << 30;
/// A manifest's bytes at most (50 000 files of long names).
pub const MAX_MANIFEST_BYTES: u64 = 8 << 20;
const VERSION: u8 = 2;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRef {
    /// Its place in the folder, `/`-separated, checked by [`valid_rel`] before anything is written.
    pub rel: String,
    pub size: u64,
    pub hash: Id,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub v: u8,
    /// Sorted by `rel`, each once.
    pub files: Vec<FileRef>,
}

impl Manifest {
    /// The canonical manifest of these files (sorted).
    pub fn of(mut files: Vec<FileRef>) -> Manifest {
        files.sort_by(|a, b| a.rel.cmp(&b.rel));
        Manifest { v: VERSION, files }
    }

    /// The capture's id: what names it everywhere, and what its copy is checked against.
    pub fn id(&self) -> Id {
        id_of_manifest(&self.to_bytes())
    }

    /// All its bytes; `None` when the sum does not fit (a peer's numbers are never trusted to add up).
    pub fn bytes(&self) -> Option<u64> {
        self.files.iter().try_fold(0u64, |t, f| t.checked_add(f.size))
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        postcard::to_stdvec(self).unwrap_or_default()
    }

    /// `None` for anything too large, of another version, not canonical (unsorted, a duplicate), with a path that could
    /// leave the folder, without `manifest.json`, or whose sizes do not add up within [`MAX_BYTES`].
    pub fn from_bytes(b: &[u8]) -> Option<Manifest> {
        if b.len() as u64 > MAX_MANIFEST_BYTES {
            return None;
        }
        let m: Manifest = postcard::from_bytes(b).ok()?;
        let sorted = m.files.windows(2).all(|w| w[0].rel < w[1].rel);
        let ok = m.v == VERSION
            && sorted
            && m.files.len() <= MAX_FILES
            && m.bytes().is_some_and(|t| t <= MAX_BYTES)
            && m.files.iter().all(|f| valid_rel(&f.rel))
            && m.files.iter().any(|f| f.rel == MANIFEST_FILE);
        ok.then_some(m)
    }
}

/// A capture's id from its manifest's bytes.
pub fn id_of_manifest(bytes: &[u8]) -> Id {
    let mut h = blake3::Hasher::new_derive_key("orbiters-pictures 2026-12-01 capture id");
    h.update(bytes);
    *h.finalize().as_bytes()
}

/// A relative path that stays inside its folder on every platform: plain names joined by `/`, no `..`, no root, no drive,
/// no backslash or colon, no empty part, nothing reserved by Windows.
pub fn valid_rel(rel: &str) -> bool {
    if rel.is_empty() || rel.len() > 512 || rel.contains('\\') || rel.contains(':') || rel.starts_with('/') {
        return false;
    }
    rel.split('/').all(|part| {
        let upper = part.split('.').next().unwrap_or("").to_ascii_uppercase();
        let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") || ((upper.starts_with("COM") || upper.starts_with("LPT")) && upper.len() == 4);
        !part.is_empty() && part != "." && part != ".." && !reserved && !part.ends_with(' ') && !part.ends_with('.') && part.chars().all(|c| c >= ' ' && !"<>\"|?*".contains(c))
    }) && Path::new(rel).components().all(|c| matches!(c, Component::Normal(_)))
}

/// Lists every file of the capture in `dir` with its hash (`hash_of(path, its metadata)`: the scan's cache). Links and
/// reparse points are skipped, never followed. An error for a folder without `manifest.json`, or too large to move.
pub fn build(dir: &Path, hash_of: &mut dyn FnMut(&Path, &std::fs::Metadata) -> std::io::Result<Id>) -> std::io::Result<Manifest> {
    if !dir.join(MANIFEST_FILE).is_file() {
        return Err(std::io::Error::other("not a capture"));
    }
    let mut files = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), String::new())];
    let mut total = 0u64;
    while let Some((at, prefix)) = stack.pop() {
        for item in std::fs::read_dir(&at)? {
            let item = item?;
            let path = item.path();
            if fsx::is_link(&path) {
                continue;
            }
            let name = item.file_name().to_string_lossy().into_owned();
            let rel = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
            let meta = std::fs::symlink_metadata(&path)?;
            if meta.is_dir() {
                stack.push((path, rel));
            } else if meta.is_file() && valid_rel(&rel) {
                total = total.saturating_add(meta.len());
                if files.len() >= MAX_FILES || total > MAX_BYTES {
                    return Err(std::io::Error::other("capture too large to move"));
                }
                files.push(FileRef { rel, size: meta.len(), hash: hash_of(&path, &meta)? });
            }
        }
    }
    Ok(Manifest::of(files))
}

/// Puts the blobs of `manifest` (`blob_of(hash)`: where each one is here) into `staging` (a folder of the caller's, made
/// for this transfer and empty), checks every file's size and hash, then the capture's own format (`valid`). Nothing is
/// published here ([`crate::place::publish_dir`] does, under the account's fence).
pub fn assemble(manifest: &Manifest, blob_of: &dyn Fn(&Id) -> Option<PathBuf>, staging: &Path, valid: &dyn Fn(&Path) -> bool) -> std::io::Result<()> {
    if fsx::is_link(staging) || !staging.is_dir() {
        return Err(std::io::Error::other("the staging folder is not the app's"));
    }
    for f in &manifest.files {
        if !valid_rel(&f.rel) {
            return Err(std::io::Error::other("a path outside the capture"));
        }
        let src = blob_of(&f.hash).ok_or_else(|| std::io::Error::other("a file of the capture is missing"))?;
        let dst = staging.join(Path::new(&f.rel));
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)?;
            if fsx::is_link(parent) {
                return Err(std::io::Error::other("a link inside the staging folder"));
            }
        }
        crate::place::link_or_copy_new(&src, &dst)?;
        let len = std::fs::symlink_metadata(&dst)?.len();
        if len != f.size || fsx::hash_file(&dst)? != f.hash {
            return Err(std::io::Error::other("a file of the capture arrived damaged"));
        }
    }
    if !valid(staging) {
        return Err(std::io::Error::other("not a capture this app can open"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_that_could_leave_the_folder_are_refused() {
        for bad in ["", "..", "a/../b", "/etc/x", "C:/x", "a\\b", "a//b", "./a", "a/.", "CON", "x/nul.txt", "a:b", "a?", "end."] {
            assert!(!valid_rel(bad), "{bad}");
        }
        for good in ["manifest.json", "frames/0001.qoi", "result/splat v2/scene.ply"] {
            assert!(valid_rel(good), "{good}");
        }
    }

    fn hashed(p: &Path, _: &std::fs::Metadata) -> std::io::Result<Id> {
        fsx::hash_file(p)
    }

    #[test]
    fn the_id_covers_every_file_and_a_changed_capture_is_another() {
        let dir = tempfile::tempdir().unwrap();
        let cap = dir.path().join("session-1");
        std::fs::create_dir_all(cap.join("frames")).unwrap();
        std::fs::write(cap.join(MANIFEST_FILE), br#"{"made":"up"}"#).unwrap();
        std::fs::write(cap.join("frames/1.qoi"), vec![3u8; 5000]).unwrap();
        let m = build(&cap, &mut hashed).unwrap();
        assert_eq!(Manifest::from_bytes(&m.to_bytes()), Some(m.clone()));
        // Same recording, other frames (or a reconstruction added): another id.
        std::fs::write(cap.join("frames/1.qoi"), vec![4u8; 5000]).unwrap();
        let other = build(&cap, &mut hashed).unwrap();
        assert_ne!(other.id(), m.id());
        std::fs::write(cap.join("result.ply"), b"splats").unwrap();
        assert_ne!(build(&cap, &mut hashed).unwrap().id(), other.id());
        // Not canonical, or a file outside: refused.
        let mut unsorted = m.clone();
        unsorted.files.reverse();
        assert_eq!(Manifest::from_bytes(&unsorted.to_bytes()), None);
        let mut outside = m.clone();
        outside.files[0].rel = "../x".into();
        assert_eq!(Manifest::from_bytes(&outside.to_bytes()), None);
        let mut huge = m.clone();
        huge.files[0].size = u64::MAX;
        assert_eq!(Manifest::from_bytes(&huge.to_bytes()), None, "sizes that do not add up");
    }

    #[test]
    fn assembly_checks_sizes_hashes_and_the_format() {
        let dir = tempfile::tempdir().unwrap();
        let cap = dir.path().join("c");
        std::fs::create_dir_all(&cap).unwrap();
        std::fs::write(cap.join(MANIFEST_FILE), b"{}").unwrap();
        std::fs::write(cap.join("picture.qoi"), vec![9u8; 100]).unwrap();
        let m = build(&cap, &mut hashed).unwrap();
        let blobs = dir.path().join("blobs");
        std::fs::create_dir_all(&blobs).unwrap();
        for f in &m.files {
            std::fs::copy(cap.join(&f.rel), blobs.join(crate::hex(&f.hash))).unwrap();
        }
        let blob_of = |h: &Id| Some(blobs.join(crate::hex(h)));
        let stage = dir.path().join("stage1");
        std::fs::create_dir_all(&stage).unwrap();
        assemble(&m, &blob_of, &stage, &|_| true).unwrap();
        let stage2 = dir.path().join("stage2");
        std::fs::create_dir_all(&stage2).unwrap();
        assert!(assemble(&m, &blob_of, &stage2, &|_| false).is_err(), "the format check refuses it");
        std::fs::write(blobs.join(crate::hex(&m.files[1].hash)), b"not it").unwrap();
        let stage3 = dir.path().join("stage3");
        std::fs::create_dir_all(&stage3).unwrap();
        assert!(assemble(&m, &blob_of, &stage3, &|_| true).is_err());
    }
}
