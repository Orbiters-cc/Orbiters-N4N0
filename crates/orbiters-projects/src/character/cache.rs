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

const READER: u32 = 8;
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
    #[serde(default)]
    parts: Vec<Part>,
    #[serde(default)]
    meshes: Option<Meshes>,
}

/// One thing made of a few of the files alone, by what it is and the files' stamps ([`key`]): as long as those are as they were, it is
/// taken from the character kept before instead of being made again.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Part {
    pub key: u64,
    /// Its pictures, by their place among the character's.
    pub pictures: [Option<usize>; 2],
    /// Of a painted material, bit for bit: its colour, when that is another, and its glow.
    pub color: Option<[u32; 4]>,
    pub emission: [u32; 3],
}

/// The meshes, all or none of them: they are used again when the body, its bones, its renderers and what the descriptor says of its face
/// are the same (`key`), and the files they were read from are as they were.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Meshes {
    pub key: u64,
    pub files: Vec<(PathBuf, Option<Stamp>)>,
    /// Each material slot by where it was met first: the renderer, by its place among them, and which of its materials.
    pub slots: Vec<Option<(usize, usize)>>,
    /// What was said of them.
    pub left_out: Vec<String>,
    pub missing: Vec<String>,
}

impl Meshes {
    /// Every file read so far but those that say nothing of a mesh, as it is now.
    pub(super) fn files(read: &[PathBuf], scene: &Path) -> Vec<(PathBuf, Option<Stamp>)> {
        let other = |p: &PathBuf| p == scene || p.extension().is_some_and(|e| ["mat", "shader", "controller", "anim"].iter().any(|x| e.eq_ignore_ascii_case(x)));
        let mut files: Vec<PathBuf> = read.iter().filter(|p| !other(p)).cloned().collect();
        files.sort();
        files.dedup();
        let metas: Vec<PathBuf> = files.iter().filter(|p| !p.extension().is_some_and(|e| e == "meta")).map(|p| crate::scene::prefab::meta_path(p)).collect();
        files.extend(metas);
        files.sort();
        files.dedup();
        files.into_iter().map(|p| (stamp(&p), p)).map(|(t, p)| (p, t)).collect()
    }
}

/// What of the character kept before can be used again, and what the next one keeps.
#[derive(Default)]
pub(super) struct Parts {
    before: Option<std::thread::JoinHandle<Option<Before>>>,
    /// Something of it was kept.
    pub had_some: bool,
    pub made: Vec<Part>,
    pub meshes: Option<Meshes>,
    got: Option<Before>,
}

#[derive(Default)]
pub(super) struct Before {
    parts: HashMap<u64, Part>,
    pictures: Vec<Picture>,
    meshes: Option<(Meshes, Vec<Mesh>, Faces)>,
}

/// The eyelids' and the visemes' shapes.
type Faces = ([Option<(usize, usize)>; 3], Vec<Option<(usize, usize)>>);

impl Parts {
    /// Has the character kept before read, whatever became of its project, while the caller goes on.
    pub(super) fn before(s: &Source, limits: &Limits) -> Self {
        let Some((mut f, h, size)) = open(s).filter(|(_, h, _)| !h.parts.is_empty()) else { return Self::default() };
        let limits = limits.clone();
        let read = move || {
            limits.lower_priority();
            let c = character(&mut f, size, &limits)?;
            Some(Before { parts: h.parts.into_iter().map(|p| (p.key, p)).collect(), pictures: c.pictures, meshes: h.meshes.map(|m| (m, c.meshes, (c.eyelids, c.visemes))) })
        };
        Self { before: std::thread::Builder::new().name("home-character-kept".into()).spawn(read).ok(), had_some: true, ..Self::default() }
    }

    fn before_now(&mut self) -> &mut Before {
        let before = &mut self.before;
        self.got.get_or_insert_with(|| before.take().and_then(|b| b.join().ok()).flatten().unwrap_or_default())
    }

    pub(super) fn take(&mut self) -> Before {
        self.before_now();
        self.got.take().unwrap_or_default()
    }

    /// The meshes kept before, when they are those of `key`.
    pub(super) fn meshes(&mut self, key: u64) -> Option<(Meshes, Vec<Mesh>, Faces)> {
        let kept = self.before_now().meshes.take_if(|(m, _, _)| m.key == key)?;
        kept.0.files.iter().all(|(p, t)| stamp(p) == *t).then_some(kept)
    }
}

impl Before {
    pub(super) fn get(&self, key: Option<u64>) -> Option<(&Part, [Option<Picture>; 2])> {
        let part = self.parts.get(&key?)?;
        let mut pictures = [None, None];
        for (picture, at) in pictures.iter_mut().zip(part.pictures) {
            if let Some(at) = at {
                *picture = Some(self.pictures.get(at)?.clone());
            }
        }
        Some((part, pictures))
    }
}

/// What a part is known by: what is made (`what`, all of it), and the files it is made of as they are now, with what Unity's import says
/// of them. None when one of them is not there.
pub(super) fn key(what: &str, files: &[Option<PathBuf>]) -> Option<u64> {
    let mut all = vec![];
    for p in files {
        let p = p.as_ref()?;
        all.push((p, stamp(p)?, stamp(&crate::scene::prefab::meta_path(p))));
    }
    Some(crate::scene::model::xxh64(&serde_json::to_vec(&(what, all)).ok()?, 0))
}

fn character(f: &mut File, size: usize, limits: &Limits) -> Option<Character> {
    let mut bytes = vec![0; size];
    for block in bytes.chunks_mut(1 << 20) {
        limits.check("reading cached avatar").ok()?;
        f.read_exact(block).ok()?;
    }
    let _t = takes("kept: unpacked");
    Character::read(&bytes).ok()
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

/// The character kept, when nothing it was read from changed since, and [`files_now`].
pub(super) fn read(s: &Source, limits: &Limits) -> Option<(Character, Option<u64>)> {
    let t = takes("kept: head");
    let (mut f, h, size) = open(s)?;
    let t = after(t, "kept: files looked at");
    if h.files.len() > limits.max_files {
        return None;
    }
    for (p, t) in &h.files {
        limits.check("checking avatar files").ok()?;
        if stamp(p) != *t {
            return None;
        }
    }
    let files: Vec<_> = h.files.iter().map(|(p, t)| (t, p)).collect();
    let files = serde_json::to_vec(&files).ok().map(|b| crate::scene::model::xxh64(&b, 0));
    let _t = after(t, "kept: read and unpacked");
    let c = character(&mut f, size, limits)?;
    if c.skeleton.len() > limits.max_nodes
        || c.meshes.iter().any(|m| m.indices.len() / 3 > limits.max_model_triangles || m.positions.len() > limits.max_model_memory / 80)
        || c.meshes.iter().map(|m| m.indices.len() / 3).sum::<usize>() > limits.max_loaded_triangles
    {
        return None;
    }
    let _ = disk::open(File::options().write(true), path(s)).and_then(|f| f.set_modified(SystemTime::now()));
    Some((c, files))
}

/// What is written of a character once it is shown.
pub struct Keep {
    source: Source,
    character: Arc<Character>,
    /// None: something of it was saved while it was read, and it is read again.
    files: Option<Vec<(PathBuf, Option<Stamp>)>>,
    parts: Parts,
}

impl Keep {
    /// [`files_now`] of what it was read from.
    pub fn files(&self) -> Option<u64> {
        let now: Vec<_> = self.files.as_ref()?.iter().map(|(p, t)| (t, p)).collect();
        Some(crate::scene::model::xxh64(&serde_json::to_vec(&now).ok()?, 0))
    }

    pub fn write(self) -> anyhow::Result<()> {
        let Some(files) = self.files else { return Ok(()) };
        write(&self.source, &self.character, files, self.parts)
    }
}

pub(super) fn keep(s: &Source, character: Arc<Character>, mut files: Vec<PathBuf>, parts: Parts, started: SystemTime, limits: &Limits) -> anyhow::Result<Keep> {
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
            return Ok(Keep { source: s.clone(), character, files: None, parts });
        }
        deps.push((p, t));
    }
    Ok(Keep { source: s.clone(), character, files: Some(deps), parts })
}

fn write(s: &Source, c: &Character, deps: Vec<(PathBuf, Option<Stamp>)>, parts: Parts) -> anyhow::Result<()> {
    let header = serde_json::to_vec(&Header { reader: READER, version: VERSION, source: s.clone(), files: deps, parts: parts.made, meshes: parts.meshes })?;
    anyhow::ensure!(header.len() <= HEADER, "too many avatar dependencies");
    let t = takes("  kept: packed");
    let bytes = c.write()?;
    drop(t);
    anyhow::ensure!(bytes.len() <= MOST_BYTES, "avatar too large to cache");
    let file = path(s);
    let dir = file.parent().unwrap();
    disk::create_dir_all(dir)?;
    let tmp = file.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let mut f = disk::open(File::options().write(true).create_new(true), &tmp)?;
    let result = (|| -> anyhow::Result<()> {
        f.write_all(&(header.len() as u32).to_le_bytes())?;
        f.write_all(&header)?;
        f.write_all(&bytes)?;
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

/// The meshes are kept with it.
#[cfg(test)]
pub(super) fn has_meshes(s: &Source) -> bool {
    open(s).unwrap().1.meshes.is_some()
}

/// What the kept file knows of its parts.
#[cfg(test)]
pub(super) fn parts(s: &Source) -> Vec<u64> {
    let mut keys: Vec<u64> = open(s).unwrap().1.parts.iter().map(|p| p.key).collect();
    keys.sort_unstable();
    keys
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
        let keep = keep(&s, Arc::default(), vec![scene, material.clone()], Parts::default(), started, &Limits::default()).unwrap();
        let said = keep.files();
        keep.write().unwrap();
        let kept = files_now(&s).unwrap();
        assert_eq!(said, Some(kept));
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
