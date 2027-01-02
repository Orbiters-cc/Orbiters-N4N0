//! A single atomic file per avatar. The dependencies precede the character so
//! a changed project costs only a header read. A cache miss is always recoverable.
use super::game::Asked;
use super::*;
use crate::disk;
use orbiters_character::format::{MOST_BYTES, VERSION};
use orbiters_character::parts::Part as Listed;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{Read, Write},
    path::Path,
    time::SystemTime,
};

const READER: u32 = 18;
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
    /// What was asked of the values of the game.
    asked: Vec<Asked>,
    /// The parts that were read though they are off.
    on: BTreeSet<String>,
    /// How much of each shape was wanted, where that is not as in the game.
    #[serde(default)]
    shapes: Set,
    /// The parameters that were set by hand.
    #[serde(default)]
    set: BTreeMap<String, f32>,
    listed: Vec<Listed>,
    /// How many bytes of [`Binds`] follow the character.
    binds: usize,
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

/// The meshes: each is used again where what it is read by is the same ([`One::key`]) and the files they were read from are as they
/// were, whatever else of the avatar is on or off now.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Meshes {
    pub files: Vec<(PathBuf, Option<Stamp>)>,
    /// As the character's.
    pub each: Vec<One>,
    #[serde(skip)]
    pub binds: Vec<Binds>,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct One {
    /// None: it is read again.
    pub key: Option<u64>,
    /// Its shapes for the eyelids, for the visemes the avatar names, and for those its shapes' own names say.
    pub eyelids: [Option<usize>; 3],
    pub visemes: Vec<Option<usize>>,
    pub inferred: [Option<usize>; 15],
    /// What was said of it.
    pub missing: Vec<String>,
}

/// What a mesh says of the bones it hangs from: with these it is hung on a skeleton that is another now. None: it hangs from its object.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Binds {
    pub names: Vec<String>,
    pub poses: Vec<[f32; 16]>,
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
    /// Which renderer each mesh of the character is of.
    pub owners: Vec<i64>,
    got: Option<Before>,
}

#[derive(Default)]
pub(super) struct Before {
    parts: HashMap<u64, Part>,
    pictures: Vec<Picture>,
    meshes: Option<(Meshes, Vec<Option<Mesh>>)>,
}

impl Parts {
    /// Has the character kept before read, whatever became of its project, while the caller goes on.
    pub(super) fn before(s: &Source, wearing: &Wearing, limits: &Limits) -> Self {
        let kept = open(s, wearing).or_else(|| open(s, &Wearing::default()));
        let Some(Kept { mut file, head, size }) = kept.filter(|k| !k.head.parts.is_empty()) else { return Self::default() };
        let limits = limits.clone();
        let read = move || {
            limits.lower_priority();
            let c = character(&mut file, size, &limits)?;
            let mut binds = vec![0; head.binds];
            let binds: Option<Vec<Binds>> = file.read_exact(&mut binds).ok().and_then(|_| postcard::from_bytes(&binds).ok());
            let meshes = head.meshes.zip(binds).filter(|(m, b)| m.each.len() == c.meshes.len() && b.len() == c.meshes.len());
            let meshes = meshes.map(|(m, binds)| (Meshes { binds, ..m }, c.meshes.into_iter().map(Some).collect()));
            Some(Before { parts: head.parts.into_iter().map(|p| (p.key, p)).collect(), pictures: c.pictures, meshes })
        };
        Self { before: std::thread::Builder::new().name("home-character-kept".into()).spawn(read).ok(), had_some: true, ..Self::default() }
    }

    /// Some meshes of the character went, by their places.
    pub(super) fn keep_only(&mut self, kept: &[bool]) {
        fn only<T>(all: &mut Vec<T>, kept: &[bool]) {
            let mut kept = kept.iter();
            all.retain(|_| kept.next().copied().unwrap_or(true));
        }
        only(&mut self.owners, kept);
        if let Some(m) = &mut self.meshes {
            only(&mut m.each, kept);
            only(&mut m.binds, kept);
        }
    }

    fn before_now(&mut self) -> &mut Before {
        let before = &mut self.before;
        self.got.get_or_insert_with(|| before.take().and_then(|b| b.join().ok()).flatten().unwrap_or_default())
    }

    pub(super) fn take(&mut self) -> Before {
        self.before_now();
        self.got.take().unwrap_or_default()
    }

    /// The meshes kept before, when the files they are of are as they were.
    pub(super) fn meshes(&mut self) -> Option<(Meshes, Vec<Option<Mesh>>)> {
        let kept = self.before_now().meshes.take()?;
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

/// (With parts that are off, or anything set by hand, it is another file: what is read without them stays.)
pub(super) fn path(s: &Source, wearing: &Wearing) -> PathBuf {
    let key = crate::scene::model::xxh64(&serde_json::to_vec(s).unwrap_or_default(), 0);
    let more = if wearing.on.is_empty() && wearing.shapes.is_empty() && wearing.set.is_empty() { "" } else { "-more" };
    crate::scene::cache_root().join("characters").join("files").join(format!("{key:016x}{more}.orb"))
}

/// A kept file read up to its character, and how many bytes that takes.
struct Kept {
    file: File,
    head: Header,
    size: usize,
}

fn open(s: &Source, wearing: &Wearing) -> Option<Kept> {
    open_any(s, wearing).filter(|k| k.head.reader == READER)
}

/// The same, whichever reader made it.
fn open_any(s: &Source, wearing: &Wearing) -> Option<Kept> {
    let mut file = File::open(path(s, wearing)).ok()?;
    let size = usize::try_from(file.metadata().ok()?.len()).ok()?;
    let mut len = [0; 4];
    file.read_exact(&mut len).ok()?;
    let n = u32::from_le_bytes(len) as usize;
    if n > HEADER || size.checked_sub(n + 4)? > MOST_BYTES {
        return None;
    }
    let mut header = vec![0; n];
    file.read_exact(&mut header).ok()?;
    let head: Header = serde_json::from_slice(&header).ok()?;
    let size = (size - n - 4).checked_sub(head.binds)?;
    (head.version == VERSION && &head.source == s && !head.files.is_empty()).then_some(Kept { file, head, size })
}

/// The files and the game's answers, in one number.
fn number(files: &[(Option<Stamp>, &PathBuf)], answers: &[bool]) -> Option<u64> {
    Some(crate::scene::model::xxh64(&serde_json::to_vec(&(files, answers)).ok()?, 0))
}

fn answers(asked: &[Asked], wearing: &Wearing) -> Vec<bool> {
    let values = if asked.is_empty() { Default::default() } else { wearing.values() };
    asked.iter().map(|a| a.now(&values)).collect()
}

/// The files the kept character was read from and what the game says of it, as they are now, in one number: another one, and it is
/// read again.
pub(super) fn files_now(s: &Source, wearing: &Wearing) -> Option<u64> {
    let head = open(s, wearing)?.head;
    let now: Vec<_> = head.files.iter().map(|(p, _)| (stamp(p), p)).collect();
    number(&now, &answers(&head.asked, wearing))
}

impl Header {
    /// It is of the parts and the shapes that are wanted, and of the game as it is.
    fn is_worn(&self, wearing: &Wearing) -> bool {
        self.on == wearing.on && self.shapes == wearing.shapes && self.set == wearing.set && answers(&self.asked, wearing).iter().zip(&self.asked).all(|(now, a)| *now == a.yes)
    }
}

/// The kept character is of the files and the game as they are.
pub(super) fn is_current(s: &Source, wearing: &Wearing) -> bool {
    open(s, wearing).is_some_and(|k| k.head.is_worn(wearing) && k.head.files.iter().all(|(p, t)| stamp(p) == *t))
}

/// The character kept, when nothing it was read from changed since, with [`files_now`] and its parts.
pub(super) fn read(s: &Source, wearing: &Wearing, limits: &Limits) -> Option<(Character, Option<u64>, Vec<Listed>)> {
    let t = takes("kept: head");
    let kept = open(s, wearing)?;
    let read = whole(kept, wearing, limits, t)?;
    let _ = disk::open(File::options().write(true), path(s, wearing)).and_then(|f| f.set_modified(SystemTime::now()));
    Some(read)
}

/// The character another version of this program kept, when nothing else changed: right in all but what is read better now. To be looked
/// at until it is read anew, and for nothing else.
pub(super) fn read_before(s: &Source, wearing: &Wearing, limits: &Limits) -> Option<(Character, Vec<Listed>)> {
    let t = takes("kept by another version: head");
    let kept = open_any(s, wearing).filter(|k| k.head.reader != READER)?;
    whole(kept, wearing, limits, t).map(|(c, _, listed)| (c, listed))
}

fn whole(kept: Kept, wearing: &Wearing, limits: &Limits, t: Takes) -> Option<(Character, Option<u64>, Vec<Listed>)> {
    let Kept { mut file, head, size } = kept;
    let t = after(t, "kept: files looked at");
    if head.files.len() > limits.max_files || !head.is_worn(wearing) {
        return None;
    }
    for (p, t) in &head.files {
        limits.check("checking avatar files").ok()?;
        if stamp(p) != *t {
            return None;
        }
    }
    let files: Vec<_> = head.files.iter().map(|(p, t)| (*t, p)).collect();
    let files = number(&files, &head.asked.iter().map(|a| a.yes).collect::<Vec<_>>());
    let _t = after(t, "kept: read and unpacked");
    let c = character(&mut file, size, limits)?;
    if c.skeleton.len() > limits.max_nodes
        || c.meshes.iter().any(|m| m.indices.len() / 3 > limits.max_model_triangles || m.positions.len() > limits.max_model_memory / 80)
        || c.meshes.iter().map(|m| m.indices.len() / 3).sum::<usize>() > limits.max_loaded_triangles
    {
        return None;
    }
    Some((c, files, head.listed))
}

/// What is written of a character once it is shown.
pub struct Keep {
    character: Arc<Character>,
    /// None: something of it was saved while it was read, and it is read again.
    files: Option<Vec<(PathBuf, Option<Stamp>)>>,
    parts: Parts,
    of: Of,
}

/// What a character was read as.
pub(super) struct Of {
    pub source: Source,
    pub wearing: Wearing,
    pub asked: Vec<Asked>,
    pub listed: Vec<Listed>,
}

impl Keep {
    /// [`files_now`] of what it was read from.
    pub fn files(&self) -> Option<u64> {
        let now: Vec<_> = self.files.as_ref()?.iter().map(|(p, t)| (*t, p)).collect();
        number(&now, &self.of.asked.iter().map(|a| a.yes).collect::<Vec<_>>())
    }

    pub fn write(self) -> anyhow::Result<()> {
        let Some(files) = self.files else { return Ok(()) };
        write(self.of, &self.character, files, self.parts)
    }
}

pub(super) fn keep(of: Of, character: Arc<Character>, mut files: Vec<PathBuf>, parts: Parts, started: SystemTime, limits: &Limits) -> anyhow::Result<Keep> {
    let library = of.source.project.join("Library");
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
            return Ok(Keep { character, files: None, parts, of });
        }
        deps.push((p, t));
    }
    Ok(Keep { character, files: Some(deps), parts, of })
}

fn write(of: Of, c: &Character, deps: Vec<(PathBuf, Option<Stamp>)>, parts: Parts) -> anyhow::Result<()> {
    let file = path(&of.source, &of.wearing);
    let binds = parts.meshes.as_ref().map(|m| postcard::to_stdvec(&m.binds)).transpose()?.unwrap_or_default();
    let header = serde_json::to_vec(&Header {
        reader: READER,
        version: VERSION,
        source: of.source,
        files: deps,
        parts: parts.made,
        meshes: parts.meshes,
        asked: of.asked,
        on: of.wearing.on,
        shapes: of.wearing.shapes,
        set: of.wearing.set,
        listed: of.listed,
        binds: binds.len(),
    })?;
    anyhow::ensure!(header.len() <= HEADER, "too many avatar dependencies");
    let t = takes("  kept: packed");
    let bytes = c.write()?;
    drop(t);
    anyhow::ensure!(bytes.len() + binds.len() <= MOST_BYTES, "avatar too large to cache");
    let dir = file.parent().unwrap();
    disk::create_dir_all(dir)?;
    let tmp = file.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let mut f = disk::open(File::options().write(true).create_new(true), &tmp)?;
    let result = (|| -> anyhow::Result<()> {
        f.write_all(&(header.len() as u32).to_le_bytes())?;
        f.write_all(&header)?;
        f.write_all(&bytes)?;
        f.write_all(&binds)?;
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

/// Makes the kept file one of `reader`, with this character.
#[cfg(test)]
pub(super) fn rewritten(s: &Source, reader: u32, c: &Character) {
    let Kept { mut file, mut head, size } = open(s, &Wearing::default()).unwrap();
    let mut rest = vec![];
    file.read_to_end(&mut rest).unwrap();
    head.reader = reader;
    let head = serde_json::to_vec(&head).unwrap();
    fs::write(path(s, &Wearing::default()), [&(head.len() as u32).to_le_bytes()[..], &head, &c.write().unwrap(), &rest[size..]].concat()).unwrap();
}

/// How many of its meshes are kept to be used again.
#[cfg(test)]
pub(super) fn has_meshes(s: &Source, wearing: &Wearing) -> usize {
    open(s, wearing).unwrap().head.meshes.unwrap().each.iter().filter(|m| m.key.is_some()).count()
}

/// What the kept file knows of its parts.
#[cfg(test)]
pub(super) fn parts(s: &Source) -> Vec<u64> {
    let mut keys: Vec<u64> = open(s, &Wearing::default()).unwrap().head.parts.iter().map(|p| p.key).collect();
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
        let wearing = Wearing::default();
        assert_eq!(files_now(&s, &wearing), None);
        let started = SystemTime::now() + std::time::Duration::from_secs(60);
        let of = Of { source: s.clone(), wearing: wearing.clone(), asked: vec![], listed: vec![] };
        let keep = keep(of, Arc::default(), vec![scene, material.clone()], Parts::default(), started, &Limits::default()).unwrap();
        let said = keep.files();
        keep.write().unwrap();
        let kept = files_now(&s, &wearing).unwrap();
        assert_eq!(said, Some(kept));
        assert_eq!(files_now(&s, &wearing), Some(kept));
        fs::write(&material, "bright red").unwrap();
        assert_ne!(files_now(&s, &wearing), Some(kept));
        fs::remove_file(path(&s, &wearing)).unwrap();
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
