//! Picture ids without hashing every file at every scan: a file's id is kept with its size and change time, and hashed
//! again only when either changed. A rescan of 10 000 pictures is 10 000 `stat`s.

use crate::{capture, fsx, Entry, Id, Kind};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// One picture or capture the platform's scan found, before its id is known.
#[derive(Clone, Debug)]
pub struct Found {
    pub path: PathBuf,
    pub kind: Kind,
    pub taken: u64,
    pub world_id: String,
    pub world_name: String,
    pub instance: Option<String>,
    pub people: Vec<String>,
    pub dims: Option<[u32; 2]>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Known {
    len: u64,
    mtime: u128,
    id: Id,
    /// A capture's bytes, all its files (counted when its manifest changed).
    bytes: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    v: u8,
    items: Vec<(PathBuf, Known)>,
}

#[derive(Default)]
pub struct Hashes {
    items: HashMap<PathBuf, Known>,
    pub hashed: usize,
}

fn folder_bytes(dir: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for item in rd.flatten() {
            let p = item.path();
            if fsx::is_link(&p) {
                continue;
            }
            match std::fs::symlink_metadata(&p) {
                Ok(m) if m.is_dir() => stack.push(p),
                Ok(m) => total += m.len(),
                Err(_) => {}
            }
        }
    }
    total
}

impl Hashes {
    pub fn load(file: &Path) -> Hashes {
        let saved: Saved = std::fs::read(file).ok().and_then(|b| postcard::from_bytes(&b).ok()).filter(|s: &Saved| s.v == 1).unwrap_or_default();
        Hashes { items: saved.items.into_iter().collect(), hashed: 0 }
    }

    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        let saved = Saved { v: 1, items: self.items.iter().map(|(p, k)| (p.clone(), k.clone())).collect() };
        fsx::write_atomic(file, &postcard::to_stdvec(&saved).map_err(std::io::Error::other)?)
    }

    /// `found`'s entry: its id from the cache when its file did not change, else hashed now. `None` for a file that cannot
    /// be read (gone meanwhile, locked, a link: never followed).
    pub fn entry(&mut self, found: &Found) -> Option<Entry> {
        let keyed = match found.kind {
            Kind::Picture => found.path.clone(),
            Kind::Capture => found.path.join(capture::MANIFEST_FILE),
        };
        if fsx::is_link(&found.path) || fsx::is_link(&keyed) {
            return None;
        }
        let meta = std::fs::metadata(&keyed).ok()?;
        let (len, mtime) = (meta.len(), fsx::mtime_ns(&meta));
        let known = match self.items.get(&found.path) {
            Some(k) if k.len == len && k.mtime == mtime => k.clone(),
            _ => {
                let (id, bytes) = match found.kind {
                    Kind::Picture => (fsx::hash_file(&keyed).ok()?, len),
                    Kind::Capture => (capture::capture_id(&found.path).ok()?, folder_bytes(&found.path)),
                };
                self.hashed += 1;
                let k = Known { len, mtime, id, bytes };
                self.items.insert(found.path.clone(), k.clone());
                k
            }
        };
        let name = found.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Some(
            Entry {
                id: known.id,
                kind: found.kind,
                name,
                taken: found.taken,
                world_id: found.world_id.clone(),
                world_name: found.world_name.clone(),
                instance: found.instance.clone(),
                people: found.people.clone(),
                bytes: known.bytes,
                dims: found.dims,
                thumb: None,
            }
            .bounded(),
        )
    }

    /// The entries of a whole scan, with where each is; the cache keeps only what this scan found.
    pub fn entries(&mut self, found: &[Found]) -> Vec<(Entry, PathBuf)> {
        let out: Vec<(Entry, PathBuf)> = found.iter().filter_map(|f| Some((self.entry(f)?, f.path.clone()))).collect();
        let keep: std::collections::HashSet<&PathBuf> = found.iter().map(|f| &f.path).collect();
        self.items.retain(|p, _| keep.contains(p));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(path: PathBuf, kind: Kind) -> Found {
        Found { path, kind, taken: 1, world_id: "wrld_x".into(), world_name: "Made-up".into(), instance: None, people: vec![], dims: None }
    }

    #[test]
    fn a_file_is_hashed_once_until_it_changes() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.png");
        std::fs::write(&p, b"one").unwrap();
        let mut h = Hashes::default();
        let e = h.entries(&[found(p.clone(), Kind::Picture)]);
        assert_eq!(e[0].0.id, fsx::hash_file(&p).unwrap());
        assert_eq!(h.hashed, 1);
        h.entries(&[found(p.clone(), Kind::Picture)]);
        assert_eq!(h.hashed, 1, "unchanged: not hashed again");
        std::fs::write(&p, b"two, longer").unwrap();
        let e = h.entries(&[found(p.clone(), Kind::Picture)]);
        assert_eq!((h.hashed, e[0].0.id), (2, fsx::hash_file(&p).unwrap()));
        let file = dir.path().join("hashes.bin");
        h.save(&file).unwrap();
        let mut again = Hashes::load(&file);
        again.entries(&[found(p, Kind::Picture)]);
        assert_eq!(again.hashed, 0);
    }

    #[test]
    fn a_capture_is_named_by_its_manifest_and_sized_whole() {
        let dir = tempfile::tempdir().unwrap();
        let c = dir.path().join("s");
        std::fs::create_dir_all(c.join("frames")).unwrap();
        std::fs::write(c.join("manifest.json"), b"{}").unwrap();
        std::fs::write(c.join("frames/1"), vec![0u8; 1000]).unwrap();
        let mut h = Hashes::default();
        let e = h.entries(&[found(c.clone(), Kind::Capture)]);
        assert_eq!(e[0].0.id, capture::capture_id(&c).unwrap());
        assert_eq!(e[0].0.bytes, 1002);
        assert_eq!(e[0].0.name, "s");
    }
}
