//! Picture ids without hashing every file at every scan: a file's hash is kept in the store with its size and change time
//! (sealed; its row named by a keyed hash of its path, never the path), and hashed again only when either changed. A rescan
//! of 10 000 pictures is 10 000 `stat`s; a 3D capture's files are each hashed once, its manifest made from them
//! ([`crate::capture::build`]).

use crate::capture::{self, Manifest};
use crate::db::{err, Db};
use crate::{fsx, Entry, Id, Kind};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Known {
    len: u64,
    mtime: u128,
    hash: Id,
}

/// What a scan found, with ids: the entries and where each is, and each capture's manifest.
#[derive(Default)]
pub struct Scanned {
    pub entries: Vec<(Entry, PathBuf)>,
    pub captures: Vec<(Id, Manifest, PathBuf)>,
}

pub struct Hashes {
    db: Arc<Db>,
    touched: HashSet<[u8; 32]>,
    /// Files hashed by the last scan (the others came from the cache).
    pub hashed: usize,
}

impl Hashes {
    pub fn new(db: Arc<Db>) -> Hashes {
        Hashes { db, touched: HashSet::new(), hashed: 0 }
    }

    /// A file's hash, from the cache when its size and change time did not change. Never through a link.
    fn hash(&mut self, path: &Path, meta: &std::fs::Metadata) -> std::io::Result<Id> {
        let key = self.db.path_key(path);
        self.touched.insert(key);
        let (len, mtime) = (meta.len(), fsx::mtime_ns(meta));
        let cached: Option<Vec<u8>> = self.db.lock().query_row("SELECT data FROM files WHERE pkey=?1", [key.as_slice()], |r| r.get(0)).ok();
        if let Some(k) = cached.and_then(|d| self.db.unseal("files", &key, &d)).and_then(|b| postcard::from_bytes::<Known>(&b).ok()) {
            if k.len == len && k.mtime == mtime {
                return Ok(k.hash);
            }
        }
        let hash = fsx::hash_file(path)?;
        self.hashed += 1;
        let data = self.db.seal("files", &key, &postcard::to_stdvec(&Known { len, mtime, hash }).map_err(std::io::Error::other)?);
        self.db.lock().execute("INSERT OR REPLACE INTO files(pkey, data) VALUES(?1, ?2)", params![key.as_slice(), data]).map_err(err)?;
        Ok(hash)
    }

    /// The entries of a whole scan; the cache keeps only what this scan looked at. A file that cannot be read (gone
    /// meanwhile, locked, a link: never followed) is left out.
    pub fn scan(&mut self, found: &[Found]) -> Scanned {
        self.touched.clear();
        self.hashed = 0;
        let mut out = Scanned::default();
        for f in found {
            if fsx::is_link(&f.path) {
                continue;
            }
            let (id, bytes) = match f.kind {
                Kind::Picture | Kind::Video => {
                    let Ok(meta) = std::fs::symlink_metadata(&f.path) else { continue };
                    if !meta.is_file() {
                        continue;
                    }
                    let Ok(hash) = self.hash(&f.path, &meta) else { continue };
                    (hash, meta.len())
                }
                Kind::Capture => {
                    let Ok(manifest) = capture::build(&f.path, &mut |p, m| self.hash(p, m)) else { continue };
                    let Some(bytes) = manifest.bytes() else { continue };
                    let id = manifest.id();
                    out.captures.push((id, manifest, f.path.clone()));
                    (id, bytes)
                }
            };
            let name = f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let entry = Entry {
                id,
                kind: f.kind,
                name,
                taken: f.taken,
                world_id: f.world_id.clone(),
                world_name: f.world_name.clone(),
                instance: f.instance.clone(),
                people: f.people.clone(),
                bytes,
                dims: f.dims,
                thumb: None,
            }
            .bounded();
            out.entries.push((entry, f.path.clone()));
        }
        // Rows of files this scan did not see go.
        let conn = self.db.lock();
        let keys: Vec<Vec<u8>> = conn.prepare("SELECT pkey FROM files").and_then(|mut s| s.query_map([], |r| r.get(0))?.collect()).unwrap_or_default();
        for k in keys {
            if <[u8; 32]>::try_from(k.as_slice()).is_ok_and(|k| !self.touched.contains(&k)) {
                let _ = conn.execute("DELETE FROM files WHERE pkey=?1", [k.as_slice()]);
            }
        }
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
    fn a_file_is_hashed_once_until_it_changes_and_no_path_is_kept_in_clear() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("Secret_Name.png");
        std::fs::write(&p, b"one").unwrap();
        let db = Arc::new(Db::open(&dir.path().join("s.db"), &[1; 32]).unwrap());
        let mut h = Hashes::new(db.clone());
        let e = h.scan(&[found(p.clone(), Kind::Picture)]).entries;
        assert_eq!(e[0].0.id, fsx::hash_file(&p).unwrap());
        assert_eq!(h.hashed, 1);
        h.scan(&[found(p.clone(), Kind::Picture)]);
        assert_eq!(h.hashed, 0, "unchanged: not hashed again");
        std::fs::write(&p, b"two, longer").unwrap();
        let e = h.scan(&[found(p.clone(), Kind::Picture)]).entries;
        assert_eq!((h.hashed, e[0].0.id), (1, fsx::hash_file(&p).unwrap()));
        drop(h);
        drop(db);
        let raw = std::fs::read(dir.path().join("s.db")).unwrap();
        assert!(!raw.windows(11).any(|w| w == b"Secret_Name"), "the path is not in the store's file");
    }

    #[test]
    fn a_capture_is_named_by_all_its_files_and_sized_whole() {
        let dir = tempfile::tempdir().unwrap();
        let c = dir.path().join("s");
        std::fs::create_dir_all(c.join("frames")).unwrap();
        std::fs::write(c.join("manifest.json"), b"{}").unwrap();
        std::fs::write(c.join("frames/1"), vec![0u8; 1000]).unwrap();
        let mut h = Hashes::new(Arc::new(Db::in_memory(&[1; 32])));
        let s = h.scan(&[found(c.clone(), Kind::Capture)]);
        assert_eq!(s.entries[0].0.id, s.captures[0].1.id());
        assert_eq!(s.entries[0].0.bytes, 1002);
        assert_eq!(s.entries[0].0.name, "s");
    }
}
