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
    fn hash(&mut self, path: &Path, meta: &std::fs::Metadata, cached_only: bool, stop: &dyn Fn() -> bool) -> std::io::Result<Option<Id>> {
        let key = self.db.path_key(path);
        self.touched.insert(key);
        let (len, mtime) = (meta.len(), fsx::mtime_ns(meta));
        let cached: Option<Vec<u8>> = self.db.lock().query_row("SELECT data FROM files WHERE pkey=?1", [key.as_slice()], |r| r.get(0)).ok();
        if let Some(k) = cached.and_then(|d| self.db.unseal("files", &key, &d)).and_then(|b| postcard::from_bytes::<Known>(&b).ok()) {
            if k.len == len && k.mtime == mtime {
                return Ok(Some(k.hash));
            }
        }
        if cached_only || stop() {
            return Ok(None);
        }
        let Some(hash) = fsx::hash_file_stop(path, stop)? else { return Ok(None) };
        let after = std::fs::symlink_metadata(path)?;
        if stop() || !after.is_file() || after.len() != len || fsx::mtime_ns(&after) != mtime {
            return Ok(None);
        }
        self.hashed += 1;
        let data = self.db.seal("files", &key, &postcard::to_stdvec(&Known { len, mtime, hash }).map_err(std::io::Error::other)?);
        self.db.lock().execute("INSERT OR REPLACE INTO files(pkey, data) VALUES(?1, ?2)", params![key.as_slice(), data]).map_err(err)?;
        Ok(Some(hash))
    }

    /// The entries of a whole scan; the cache keeps only what this scan looked at. A file that cannot be read (gone
    /// meanwhile, locked, a link: never followed) is left out.
    pub fn scan(&mut self, found: &[Found]) -> Scanned {
        self.discover(found, false, &|| false).0
    }

    /// The initial publication needs no reads of uncached video contents. Keep
    /// valid cached videos listed throughout a rescan, even while the game runs.
    pub fn first(&mut self, found: &[Found], stop: &dyn Fn() -> bool) -> (Scanned, Vec<Found>) {
        self.discover(found, true, stop)
    }

    fn discover(&mut self, found: &[Found], defer: bool, stop: &dyn Fn() -> bool) -> (Scanned, Vec<Found>) {
        self.touched.clear();
        self.hashed = 0;
        let mut out = Scanned::default();
        let mut pending = Vec::new();
        for f in found {
            if stop() {
                return (Scanned::default(), Vec::new());
            }
            if !self.include(&mut out, f, defer, stop) && defer && f.kind == Kind::Video {
                pending.push(f.clone());
            }
        }
        pending.sort_by_key(|v| std::cmp::Reverse(v.taken));

        // Rows of files this scan did not see go.
        let conn = self.db.lock();
        let keys: Vec<Vec<u8>> = conn.prepare("SELECT pkey FROM files").and_then(|mut s| s.query_map([], |r| r.get(0))?.collect()).unwrap_or_default();
        for k in keys {
            if stop() {
                break;
            }
            if <[u8; 32]>::try_from(k.as_slice()).is_ok_and(|k| !self.touched.contains(&k)) {
                let _ = conn.execute("DELETE FROM files WHERE pkey=?1", [k.as_slice()]);
            }
        }
        (out, pending)
    }

    /// Hash only the next batch without evicting any other file from the cache.
    pub fn videos(&mut self, batch: &[Found], stop: &dyn Fn() -> bool) -> Scanned {
        let mut out = Scanned::default();
        for f in batch {
            if stop() {
                break;
            }
            if f.kind == Kind::Video {
                self.include(&mut out, f, false, stop);
            }
        }
        out
    }

    fn include(&mut self, out: &mut Scanned, f: &Found, defer: bool, stop: &dyn Fn() -> bool) -> bool {
        if fsx::is_link(&f.path) {
            return false;
        }
        let (id, bytes) = match f.kind {
            Kind::Picture | Kind::Video => {
                let Ok(meta) = std::fs::symlink_metadata(&f.path) else { return false };
                if !meta.is_file() {
                    return false;
                }
                let Ok(Some(hash)) = self.hash(&f.path, &meta, defer && f.kind == Kind::Video, stop) else { return false };
                (hash, meta.len())
            }
            Kind::Capture => {
                let Ok(manifest) =
                    capture::build(&f.path, &mut |p, m| self.hash(p, m, false, stop)?.ok_or_else(|| std::io::Error::from(std::io::ErrorKind::Interrupted)))
                else {
                    return false;
                };
                let Some(bytes) = manifest.bytes() else { return false };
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
        true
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

    #[test]
    fn only_uncached_videos_wait_and_cancellation_does_not_publish_a_partial_id() {
        let dir = tempfile::tempdir().unwrap();
        let db = Arc::new(Db::in_memory(&[1; 32]));
        let mut h = Hashes::new(db.clone());
        let mut index = crate::index::LocalIndex::open(db);
        let mut items = Vec::new();
        for (taken, kind) in [(1u8, Kind::Video), (2, Kind::Picture), (3, Kind::Video)] {
            let path = dir.path().join(taken.to_string());
            std::fs::write(&path, [taken]).unwrap();
            let mut item = found(path, kind);
            item.taken = taken.into();
            items.push(item);
        }
        let (initial, pending) = h.first(&items, &|| false);
        assert_eq!(h.hashed, 1);
        assert_eq!(initial.entries[0].0.kind, Kind::Picture);
        assert_eq!(pending.iter().map(|v| v.taken).collect::<Vec<_>>(), [3, 1]);
        index.update(initial.entries).unwrap();
        assert!(h.videos(&pending, &|| true).entries.is_empty());
        index.add_videos(h.videos(&pending[..1], &|| false).entries).unwrap();
        assert_eq!(index.len(), 2);
        let (again, still_waiting) = h.first(&items, &|| false);
        assert_eq!((again.entries.len(), still_waiting.len(), h.hashed), (2, 1, 0));
        assert_eq!(still_waiting[0].taken, 1);
    }
}
