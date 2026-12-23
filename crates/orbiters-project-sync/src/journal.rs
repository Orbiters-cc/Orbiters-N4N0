//! A durable intent precedes all renames. No replacement rename is allowed.
//! Replay identifies a finished move by the destination object's volume and id.
//! The existing root and Temp/UnityLockfile stay in place for an update.
use super::*;
use owned::FileId;

#[derive(Clone, Serialize, Deserialize)]
pub struct Backup {
    pub path: PathBuf,
    pub identity: FileId,
    pub time: u64,
    pub bytes: u64,
    pub revision: Id,
    pub portable: BTreeMap<String, String>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Move {
    from: PathBuf,
    to: PathBuf,
    id: FileId,
    hash: Option<Id>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Job {
    pub key: Key,
    pub dest: PathBuf,
    pub stage: PathBuf,
    pub revision: Id,
    pub conflict: bool,
    pub restore_copy: bool,
    pub old: Option<Backup>,
    root: FileId,
    pub staged: FileId,
    moves: Vec<Move>,
    pub rollback: bool,
    pub package_conflict: Option<String>,
}
const MAX_BACKUPS: u64 = 128 << 30;
pub struct Difference {
    pub removed: Vec<usize>,
    pub incoming: Vec<usize>,
    pub retained: u64,
}
impl Difference {
    pub fn between(cache: &[scan::Source], entries: &[Entry]) -> Self {
        let mut removed = Vec::new();
        let mut incoming = Vec::new();
        let mut retained = 0;
        let (mut i, mut j) = (0, 0);
        while i < cache.len() || j < entries.len() {
            let previous = cache.get(i).map(|s| &s.entry);
            let next = entries.get(j);
            if previous == next {
                i += 1;
                j += 1;
                continue;
            }
            if let Some(old) = previous.filter(|e| next.is_none_or(|v| e.file.rel <= v.file.rel)) {
                removed.push(i);
                retained += old.file.size + cache[i].local.as_ref().map_or(0, |b| b.len() as u64);
                i += 1;
            }
            if next.is_some_and(|e| previous.is_none_or(|v| e.file.rel <= v.file.rel)) {
                incoming.push(j);
                j += 1;
            }
        }
        Self { removed, incoming, retained }
    }
    pub fn check_budget(&self, b: &Book) -> Result<()> {
        let bytes = b.pairs.values().flat_map(|p| &p.backups).fold(self.retained, |n, old| n.saturating_add(old.bytes));
        if bytes > MAX_BACKUPS {
            return Err(Reason::BackupFull);
        }
        Ok(())
    }
}

impl Job {
    pub fn plan(key: Key, dest: PathBuf, part: &Partial, conflict: bool, restore_copy: bool) -> Result<Self> {
        if !owned::is_same(&part.path, part.folder) {
            return Err(Reason::Recovery);
        }
        if dest.try_exists()? {
            return Err(Reason::Changed);
        }
        let moves = vec![Move { from: part.path.clone(), to: dest.clone(), id: part.folder, hash: None }];
        Ok(Self {
            key,
            dest,
            stage: part.path.clone(),
            revision: part.revision,
            conflict,
            restore_copy,
            old: None,
            root: part.folder,
            staged: part.folder,
            moves,
            rollback: false,
            package_conflict: None,
        })
    }

    pub fn update(key: Key, folder: &Folder, part: &Partial, cache: &[scan::Source], entries: &[Entry], diff: &Difference) -> Result<Self> {
        let dest = &folder.path;
        if !owned::is_same(dest, folder.identity) || !owned::is_same(&part.path, part.folder) {
            return Err(Reason::Changed);
        }
        let path = private_dir(dest.parent().ok_or(Reason::Disk)?)?;
        let mut old = Backup {
            identity: owned::id_of(&path)?,
            path,
            time: discovery::now(),
            bytes: diff.retained,
            revision: folder.card.revision,
            portable: BTreeMap::new(),
        };
        let mut moves = Vec::new();
        // Empty directories get individual slots, separate from the retained files.
        // Children leave before their parents. New parents arrive before children.
        for &i in diff.removed.iter().rev() {
            let src = &cache[i];
            let entry = &src.entry;
            let rel = &entry.file.rel;
            let from = scan::disk_path(dest, rel, cache);
            let to = if entry.dir { old.path.join(fresh()) } else { old.path.join(rel) };
            if !entry.dir {
                fs::create_dir_all(to.parent().ok_or(Reason::Name)?)?;
                if let Some(bytes) = &src.made {
                    // Preserve the portable bytes separately for a future independent
                    // recovery. The retained original keeps its local references.
                    let version = fresh();
                    fsx::write_atomic(&old.path.join(&version), bytes)?;
                    old.portable.insert(rel.clone(), version);
                }
            }
            let hash = if entry.dir { None } else { Some(src.disk_hash()) };
            moves.push(Move { id: owned::id_of(&from)?, from, to, hash });
        }
        for &i in &diff.incoming {
            let entry = &entries[i];
            let rel = &entry.file.rel;
            let from = if entry.dir {
                let p = old.path.join(fresh());
                fs::create_dir(&p)?;
                p
            } else {
                part.path.join(rel)
            };
            let hash = if entry.dir { None } else { Some(entry.file.hash) };
            moves.push(Move { id: owned::id_of(&from)?, from, to: scan::disk_path(dest, rel, cache), hash });
        }
        sync_dir(&old.path)?;
        Ok(Self {
            key,
            dest: dest.clone(),
            stage: part.path.clone(),
            revision: part.revision,
            conflict: false,
            restore_copy: false,
            old: Some(old),
            root: folder.identity,
            staged: part.folder,
            moves,
            rollback: false,
            package_conflict: None,
        })
    }

    pub fn use_local(&mut self, portable: &Path, local: PathBuf, hash: Id) -> Result<()> {
        let movement = self.moves.iter_mut().find(|m| m.from == portable).ok_or(Reason::Recovery)?;
        movement.id = owned::id_of(&local)?;
        movement.hash = Some(hash);
        movement.from = local;
        Ok(())
    }

    pub fn untouched(&self) -> bool {
        self.old.as_ref().is_some_and(|old| owned::is_same(&old.path, old.identity))
            && owned::is_same(&self.dest, self.root)
            && owned::is_same(&self.stage, self.staged)
            && self.moves.iter().all(|m| !owned::is_same(&m.to, m.id))
    }

    pub fn apply(&self, between: impl Fn(usize) -> Result<()>, mark_rollback: impl FnOnce() -> Result<()>) -> Result<()> {
        let _lock = if let Some(old) = &self.old {
            if !owned::is_same(&old.path, old.identity) || !owned::is_same(&self.dest, self.root) || !owned::is_same(&self.stage, self.staged) {
                return Err(Reason::Recovery);
            }
            scan::closed(&self.dest)?;
            for rel in ["Temp", "Temp/UnityLockfile"] {
                if fsx::is_link(&self.dest.join(rel)) {
                    return Err(Reason::Link);
                }
            }
            Some(orbiters_projects::storage::project_lock(&self.dest).map_err(|_| Reason::UnityOpen)?)
        } else {
            None
        };
        if self.rollback {
            return self.undo(&between);
        }
        between(0)?;
        for (i, m) in self.moves.iter().enumerate() {
            let result = (|| {
                if !owned::is_same(&m.to, m.id) {
                    if !owned::is_same(&m.from, m.id) {
                        return Err(Reason::Changed);
                    }
                    if self.old.is_some() {
                        m.check(&m.from)?
                    }
                    rename(&m.from, &m.to)?;
                }
                // A writer could have held this file open across the rename.
                if self.old.is_some() {
                    m.check_hash(&m.to)?
                }
                Ok(())
            })();
            if let Err(e) = result {
                if self.old.is_some() && matches!(e, Reason::Changed | Reason::Link) {
                    mark_rollback()?;
                    return self.undo(&between);
                }
                return Err(e);
            }
            between(i + 1)?;
        }
        #[cfg(windows)]
        if self.old.is_none() {
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_NORMAL};
            let name: Vec<_> = self.dest.as_os_str().encode_wide().chain([0]).collect();
            // SAFETY: the published directory still has its staging identity.
            if !owned::is_same(&self.dest, self.staged) || unsafe { SetFileAttributesW(name.as_ptr(), FILE_ATTRIBUTE_NORMAL) } == 0 {
                return Err(Reason::Disk);
            }
        }
        Ok(())
    }
    fn undo(&self, between: &impl Fn(usize) -> Result<()>) -> Result<()> {
        for (i, m) in self.moves.iter().rev().enumerate() {
            if owned::is_same(&m.to, m.id) {
                // A file already installed may have been edited in the meantime.
                // Never put such an edit into disposable staging.
                if m.to.starts_with(&self.dest) {
                    m.check(&m.to).map_err(|_| Reason::Recovery)?;
                }
                rename(&m.to, &m.from).map_err(|_| Reason::Recovery)?;
                between(self.moves.len() + i + 1)?;
            }
        }
        Err(Reason::Changed)
    }

    #[cfg(test)]
    pub fn steps(&self) -> usize {
        self.moves.len()
    }

    pub fn finish(&self, b: &mut Book) -> Result<()> {
        let p = b.pairs.entry(self.key.tag()).or_default();
        if self.conflict {
            p.conflict = Some(self.dest.clone());
            p.package_conflict = self.package_conflict.clone();
        } else if !self.restore_copy {
            p.common = Some(self.revision);
            p.destination = Some(self.dest.clone());
            p.requested = false;
            if let Some(old) = &self.old {
                p.backups.push(old.clone())
            }
        }
        if self.restore_copy {
            p.backups.pop();
        } else {
            p.partial = None;
        }
        p.issue = None;
        p.restore = Some(self.dest.clone());
        let id = if self.conflict || self.restore_copy { fresh() } else { self.key.id.clone() };
        let mut card = b.remote.get(&self.key.device).and_then(|v| v.iter().find(|c| c.id == self.key.id)).ok_or(Reason::Recovery)?.clone();
        card.id = id.clone();
        card.revision = self.revision;
        card.common = None;
        card.stopped = false;
        card.error = Some(Reason::Restore);
        let mut f = Folder { path: self.dest.clone(), identity: self.root, card, cache: String::new(), count: 0, outside: false, registered: true };
        if let Some(prev) = b.local.get(&id) {
            f.cache = prev.cache.clone();
            f.count = prev.count
        }
        b.local.insert(id, f);
        b.generation = b.generation.wrapping_add(1);
        b.journal = None;
        Ok(())
    }
}

impl Move {
    fn check(&self, path: &Path) -> Result<()> {
        self.check_hash(path)?;
        if self.hash.is_none() && fs::read_dir(path)?.next().is_some() {
            return Err(Reason::Changed);
        }
        Ok(())
    }
    fn check_hash(&self, path: &Path) -> Result<()> {
        if path.ancestors().any(fsx::is_link) {
            return Err(Reason::Link);
        }
        if let Some(hash) = self.hash {
            if fsx::hash_file(path)? != hash {
                return Err(Reason::Changed);
            }
        }
        Ok(())
    }
}
fn rename(from: &Path, to: &Path) -> Result<()> {
    if from.ancestors().chain(to.ancestors()).any(fsx::is_link) {
        return Err(Reason::Link);
    }
    if to.try_exists()? {
        return Err(Reason::Changed);
    }
    fsx::rename_new(from, to).map_err(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { Reason::Changed } else { e.into() })?;
    sync_dir(from.parent().ok_or(Reason::Disk)?)?;
    sync_dir(to.parent().ok_or(Reason::Disk)?)
}

pub fn private_dir(parent: &Path) -> Result<PathBuf> {
    if parent.ancestors().any(fsx::is_link) {
        return Err(Reason::Link);
    }
    let path = parent.join(format!(".orbiters-{}", fresh()));
    fs::create_dir(&path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN};
        let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: NUL terminated, held until SetFileAttributesW returns.
        if unsafe { SetFileAttributesW(name.as_ptr(), FILE_ATTRIBUTE_HIDDEN) } == 0 {
            return Err(Reason::Disk);
        }
    }
    sync_dir(parent)?;
    Ok(path)
}

pub fn discard(path: &Path, id: FileId) -> Result<()> {
    if !owned::is_same(path, id) || !path.file_name().is_some_and(|s| s.to_string_lossy().starts_with(".orbiters-")) || path.ancestors().any(fsx::is_link) {
        return Err(Reason::Recovery);
    }
    fs::remove_dir_all(path)?;
    Ok(())
}
pub fn expire(b: &mut Book) {
    for pair in b.pairs.values_mut() {
        pair.backups.retain(|v| discovery::now().saturating_sub(v.time) < 7 * 86400 || discard(&v.path, v.identity).is_err());
    }
}
