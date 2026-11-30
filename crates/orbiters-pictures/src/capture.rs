//! A 3D capture (a folder of many files) moves as one unit: its holder lists every file with its size and BLAKE3 hash in
//! a manifest (made on request, [`build`]), the manifest travels as a blob verified by its hash, then every file as a
//! blob verified by its own; the folder is assembled aside and appears under its final name only when whole ([`assemble`]).
//!
//! A capture's id is the BLAKE3 (purpose-labelled) of its `manifest.json`, the file the capture was recorded with: cheap
//! to know at every scan (no need to hash gigabytes), the same on every device that holds a copy, and checked again on
//! the copy before it is shown.

use crate::{fsx, Id};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

/// The file whose bytes name a capture.
pub const MANIFEST_FILE: &str = "manifest.json";
pub const MAX_FILES: usize = 50_000;
pub const MAX_BYTES: u64 = 64 << 30;

/// A capture's id from the bytes of its `manifest.json`.
pub fn id_of_manifest(bytes: &[u8]) -> Id {
    let mut h = blake3::Hasher::new_derive_key("orbiters-pictures 2026-11-30 capture id");
    h.update(bytes);
    *h.finalize().as_bytes()
}

/// The id of the capture in `dir`.
pub fn capture_id(dir: &Path) -> std::io::Result<Id> {
    Ok(id_of_manifest(&std::fs::read(dir.join(MANIFEST_FILE))?))
}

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
    pub id: Id,
    pub files: Vec<FileRef>,
}

impl Manifest {
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        postcard::to_stdvec(self).unwrap_or_default()
    }

    /// `None` for garbage, another version, too many files, a path that could leave the folder, or no `manifest.json`.
    pub fn from_bytes(b: &[u8]) -> Option<Manifest> {
        let m: Manifest = postcard::from_bytes(b).ok()?;
        let ok = m.v == 1
            && m.files.len() <= MAX_FILES
            && m.bytes() <= MAX_BYTES
            && m.files.iter().all(|f| valid_rel(&f.rel))
            && m.files.iter().any(|f| f.rel == MANIFEST_FILE);
        let mut rels: Vec<&str> = m.files.iter().map(|f| f.rel.as_str()).collect();
        rels.sort_unstable();
        rels.dedup();
        (ok && rels.len() == m.files.len()).then_some(m)
    }
}

/// A relative path that stays inside its folder on every platform: plain names joined by `/`, no `..`, no root, no
/// drive, no backslash or colon, no empty part, nothing reserved by Windows.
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

/// Lists every file of the capture in `dir` with its hash (the holder, on request, off the network's threads). Links and
/// reparse points are skipped, never followed.
pub fn build(dir: &Path) -> std::io::Result<Manifest> {
    let id = capture_id(dir)?;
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
                total += meta.len();
                if files.len() >= MAX_FILES || total > MAX_BYTES {
                    return Err(std::io::Error::other("capture too large to move"));
                }
                files.push(FileRef { rel, size: meta.len(), hash: fsx::hash_file(&path)? });
            }
        }
    }
    files.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(Manifest { v: 1, id, files })
}

/// Puts the verified blobs of `manifest` (`blob_of(hash)`: where each one is here) together in `staging` (made empty
/// first), checks every file's hash and that `manifest.json` names the capture, then renames `staging` to a free name
/// beside it built from `name` (never over a folder that is there). Gives the final folder. Nothing appears under the
/// final name unless it is whole.
pub fn assemble(manifest: &Manifest, blob_of: impl Fn(&Id) -> Option<PathBuf>, staging: &Path, dest_dir: &Path, name: &str) -> std::io::Result<PathBuf> {
    let done = put_together(manifest, blob_of, staging);
    match done {
        Ok(()) => crate::place::rename_to_free(staging, dest_dir, name),
        Err(e) => {
            let _ = std::fs::remove_dir_all(staging);
            Err(e)
        }
    }
}

fn put_together(manifest: &Manifest, blob_of: impl Fn(&Id) -> Option<PathBuf>, staging: &Path) -> std::io::Result<()> {
    if fsx::is_link(staging) {
        return Err(std::io::Error::other("the staging folder is a link"));
    }
    if staging.exists() {
        std::fs::remove_dir_all(staging)?;
    }
    std::fs::create_dir_all(staging)?;
    for f in &manifest.files {
        if !valid_rel(&f.rel) {
            return Err(std::io::Error::other("a path outside the capture"));
        }
        let src = blob_of(&f.hash).ok_or_else(|| std::io::Error::other("a file of the capture is missing"))?;
        let dst = staging.join(Path::new(&f.rel));
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)?;
        }
        crate::place::link_or_copy_new(&src, &dst)?;
        if fsx::hash_file(&dst)? != f.hash {
            return Err(std::io::Error::other("a file of the capture arrived damaged"));
        }
    }
    if capture_id(staging)? != manifest.id {
        return Err(std::io::Error::other("the capture is not the one asked for"));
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

    #[test]
    fn a_capture_is_listed_moved_and_checked_whole() {
        let dir = tempfile::tempdir().unwrap();
        let cap = dir.path().join("session-1");
        std::fs::create_dir_all(cap.join("frames")).unwrap();
        std::fs::write(cap.join(MANIFEST_FILE), br#"{"made":"up"}"#).unwrap();
        std::fs::write(cap.join("frames/1.qoi"), vec![3u8; 5000]).unwrap();
        std::fs::write(cap.join("picture.qoi"), vec![9u8; 100]).unwrap();
        let m = build(&cap).unwrap();
        assert_eq!(m.files.len(), 3);
        assert_eq!(Manifest::from_bytes(&m.to_bytes()), Some(m.clone()));
        // The blobs as they would arrive (by hash, in a cache folder).
        let blobs = dir.path().join("blobs");
        std::fs::create_dir_all(&blobs).unwrap();
        for f in &m.files {
            std::fs::copy(cap.join(&f.rel), blobs.join(crate::hex(&f.hash))).unwrap();
        }
        let dest = dir.path().join("From my devices").join("Laptop");
        std::fs::create_dir_all(&dest).unwrap();
        let staging = dest.join(".incoming-1");
        let done = assemble(&m, |h| Some(blobs.join(crate::hex(h))), &staging, &dest, "session-1").unwrap();
        assert_eq!(done, dest.join("session-1"));
        assert_eq!(capture_id(&done).unwrap(), m.id);
        assert!(!staging.exists());
        // A second copy never lands over the first.
        let again = assemble(&m, |h| Some(blobs.join(crate::hex(h))), &staging, &dest, "session-1").unwrap();
        assert_eq!(again, dest.join("session-1 (2)"));
        // A damaged file: nothing appears under a final name.
        std::fs::write(blobs.join(crate::hex(&m.files[0].hash)), b"not it").unwrap();
        assert!(assemble(&m, |h| Some(blobs.join(crate::hex(h))), &staging, &dest, "session-1").is_err());
        assert!(!dest.join("session-1 (3)").exists() && !staging.exists());
    }
}
