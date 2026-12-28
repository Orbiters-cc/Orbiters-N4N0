//! A single atomic file per avatar. The dependencies precede the character so
//! a changed project costs only a header read. A cache miss is always recoverable.
use super::*;
use crate::disk;
use orbiters_character::format::{MOST_BYTES, VERSION};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::Path,
    time::SystemTime,
};

const READER: u32 = 7;
const BUDGET: u64 = 768 << 20;
const HEADER: usize = 4 << 20;

type Stamp = (u64, SystemTime);
fn stamp(path: &Path) -> Option<Stamp> {
    let m = path.metadata().ok()?;
    Some((m.len(), m.modified().ok()?))
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Header {
    reader: u32,
    version: u32,
    source: Source,
    files: Vec<(PathBuf, Option<Stamp>)>,
}

pub(super) fn path(s: &Source) -> PathBuf {
    let key = crate::scene::model::xxh64(&serde_json::to_vec(s).unwrap_or_default(), 0);
    crate::scene::cache_root().join("characters").join("files").join(format!("{key:016x}.orb"))
}

/// The kept file of `s`, read up to its character, what it was read from, and how many bytes the character takes.
fn open(s: &Source) -> Option<(File, Header, usize)> {
    let mut f = File::open(path(s)).ok()?;
    let size = usize::try_from(f.metadata().ok()?.len()).ok()?;
    let mut len = [0; 4];
    f.read_exact(&mut len).ok()?;
    let n = u32::from_le_bytes(len) as usize;
    if n > HEADER || size.checked_sub(n + 4)? > MOST_BYTES {
        return None;
    }
    let mut header = vec![0; n];
    f.read_exact(&mut header).ok()?;
    let h: Header = serde_json::from_slice(&header).ok()?;
    (h.reader == READER && h.version == VERSION && &h.source == s && !h.files.is_empty()).then_some((f, h, size - n - 4))
}

/// The files the kept character was read from, as they are now, in one number: another one, and it is read again.
pub(super) fn files_now(s: &Source) -> Option<u64> {
    let (_, h, _) = open(s)?;
    let now: Vec<_> = h.files.into_iter().map(|(p, _)| (stamp(&p), p)).collect();
    Some(crate::scene::model::xxh64(&serde_json::to_vec(&now).ok()?, 0))
}

/// The kept character is of the files as they are.
pub(super) fn is_current(s: &Source) -> bool {
    open(s).is_some_and(|(_, h, _)| h.files.iter().all(|(p, t)| stamp(p) == *t))
}

pub(super) fn read(s: &Source, limits: &Limits) -> Option<Character> {
    let (mut f, h, size) = open(s)?;
    if h.files.len() > limits.max_files {
        return None;
    }
    for (p, t) in h.files {
        limits.check("checking avatar files").ok()?;
        if stamp(&p) != t {
            return None;
        }
    }
    let mut bytes = vec![0; size];
    for block in bytes.chunks_mut(1 << 20) {
        limits.check("reading cached avatar").ok()?;
        f.read_exact(block).ok()?;
    }
    let c = Character::read(&bytes).ok()?;
    if c.skeleton.len() > limits.max_nodes
        || c.meshes.iter().any(|m| m.indices.len() / 3 > limits.max_model_triangles || m.positions.len() > limits.max_model_memory / 80)
        || c.meshes.iter().map(|m| m.indices.len() / 3).sum::<usize>() > limits.max_loaded_triangles
    {
        return None;
    }
    let _ = disk::open(File::options().write(true), path(s)).and_then(|f| f.set_modified(SystemTime::now()));
    Some(c)
}

pub(super) fn save(s: &Source, c: &Character, mut files: Vec<PathBuf>, started: SystemTime, limits: &Limits) -> anyhow::Result<()> {
    let library = s.project.join("Library");
    let metas: Vec<_> = files
        .iter()
        .filter(|p| !p.starts_with(&library) && !p.extension().is_some_and(|e| e == "meta"))
        .map(|p| {
            let mut path = p.as_os_str().to_os_string();
            path.push(".meta");
            PathBuf::from(path)
        })
        .collect();
    files.extend(metas);
    files.sort();
    files.dedup();
    anyhow::ensure!(files.len() <= limits.max_files, "too many avatar files");
    let mut deps = Vec::new();
    for p in files {
        limits.check("saving avatar")?;
        let t = stamp(&p);
        if t.is_some_and(|(_, time)| time > started) {
            return Ok(());
        }
        deps.push((p, t));
    }
    let header = serde_json::to_vec(&Header { reader: READER, version: VERSION, source: s.clone(), files: deps })?;
    anyhow::ensure!(header.len() <= HEADER, "too many avatar dependencies");
    let bytes = c.write()?;
    anyhow::ensure!(bytes.len() <= MOST_BYTES, "avatar too large to cache");
    limits.check("saving avatar")?;
    let file = path(s);
    let dir = file.parent().unwrap();
    disk::create_dir_all(dir)?;
    let tmp = file.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let mut f = disk::open(File::options().write(true).create_new(true), &tmp)?;
    let result = (|| -> anyhow::Result<()> {
        f.write_all(&(header.len() as u32).to_le_bytes())?;
        f.write_all(&header)?;
        for block in bytes.chunks(1 << 20) {
            limits.check("saving avatar")?;
            f.write_all(block)?;
        }
        drop(f);
        disk::rename(&tmp, &file)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = disk::remove_file(tmp);
    }
    result?;
    trim(dir, BUDGET)
}

fn trim(dir: &Path, budget: u64) -> anyhow::Result<()> {
    let mut entries = vec![];
    let mut total = 0;
    for e in fs::read_dir(dir)?.flatten() {
        let path = e.path();
        if path.extension().is_some_and(|x| x == "orb") {
            let Some((size, t)) = stamp(&path) else { continue };
            entries.push((t, path, size));
            total += size;
        }
    }
    entries.sort();
    for (_, path, size) in entries {
        if total <= budget {
            break;
        }
        if disk::remove_file(path).is_ok() {
            total -= size;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Any file it was read from, saved again or gone, is seen; nothing kept says nothing.
    #[test]
    fn a_file_saved_again_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        let (scene, material) = (dir.path().join("a.unity"), dir.path().join("fur.mat"));
        fs::write(&scene, "scene").unwrap();
        fs::write(&material, "red").unwrap();
        let s = Source { project: dir.path().into(), scene_or_prefab: scene.clone(), object: "Fox".into(), avatar_id: format!("avtr_{}", uuid::Uuid::new_v4()) };
        assert_eq!(files_now(&s), None);
        let started = SystemTime::now() + std::time::Duration::from_secs(60);
        save(&s, &Character::default(), vec![scene, material.clone()], started, &Limits::default()).unwrap();
        let kept = files_now(&s).unwrap();
        assert_eq!(files_now(&s), Some(kept));
        fs::write(&material, "bright red").unwrap();
        assert_ne!(files_now(&s), Some(kept));
        fs::remove_file(path(&s)).unwrap();
    }
    #[test]
    fn least_recently_used_files_go_first() {
        let dir = tempfile::tempdir().unwrap();
        for (i, name) in ["new.orb", "old.orb", "writing.tmp"].iter().enumerate() {
            let path = dir.path().join(name);
            fs::write(&path, [0; 8]).unwrap();
            let f = File::options().write(true).open(path).unwrap();
            f.set_modified(SystemTime::now() - std::time::Duration::from_secs(i as u64 * 10)).unwrap();
        }
        trim(dir.path(), 8).unwrap();
        assert!(!dir.path().join("old.orb").exists());
        assert!(dir.path().join("new.orb").exists());
        assert!(dir.path().join("writing.tmp").exists());
    }
}
