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
}
#[derive(Clone, Serialize, Deserialize)]
struct Move {
    from: PathBuf,
    to: PathBuf,
    id: FileId,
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
    staged: FileId,
    moves: Vec<Move>,
}
const MAX_BACKUPS: u64 = 128 << 30;
impl Job {
    pub fn plan(key: Key, dest: PathBuf, part: &Partial, update: Option<(&Folder, u64)>, conflict: bool, restore_copy: bool) -> Result<Self> {
        let stage = &part.path;
        if !owned::is_same(stage, part.folder) {
            return Err(Reason::Recovery);
        }
        let mut moves = Vec::new();
        let mut old = None;
        let mut root = part.folder;
        if let Some((folder, used)) = update {
            let bytes = folder.card.bytes.ok_or(Reason::SizeUnknown)?;
            if used.saturating_add(bytes) > MAX_BACKUPS {
                return Err(Reason::BackupFull);
            }
            if !owned::is_same(&dest, folder.identity) {
                return Err(Reason::Changed);
            }
            root = folder.identity;
            let path = private_dir(dest.parent().ok_or(Reason::Disk)?)?;
            let backup = Backup { identity: owned::id_of(&path)?, path, time: discovery::now(), bytes };
            let mut hidden = Vec::new();
            for entry in fs::read_dir(&dest)? {
                let entry = entry?;
                let name = entry.file_name();
                let path = entry.path();
                if templates::left_out(name.to_str().ok_or(Reason::Name)?, 1, entry.file_type()?.is_dir(), Default::default(), true) {
                    continue;
                }
                let saved = backup.path.join(&name);
                moves.push(Move { from: path.clone(), to: saved.clone(), id: owned::id_of(&path)? });
                if entry.file_type()?.is_dir() {
                    preserve(&path, &saved, &stage.join(name), &mut hidden)?
                }
            }
            moves.extend(hidden);
            for entry in fs::read_dir(stage)? {
                let entry = entry?;
                moves.push(Move { from: entry.path(), to: dest.join(entry.file_name()), id: owned::id_of(&entry.path())? })
            }
            old = Some(backup);
        } else {
            if dest.try_exists()? {
                return Err(Reason::Changed);
            }
            moves.push(Move { from: stage.clone(), to: dest.clone(), id: part.folder });
        }
        Ok(Self { key, dest, stage: stage.clone(), revision: part.revision, conflict, restore_copy, old, root, staged: part.folder, moves })
    }

    pub fn untouched(&self) -> bool {
        self.old.is_some() && self.moves.first().is_some_and(|m| owned::is_same(&m.from, m.id) && !m.to.exists())
    }

    pub fn apply(&self, between: impl Fn(usize) -> Result<()>) -> Result<()> {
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
        between(0)?;
        for (i, m) in self.moves.iter().enumerate() {
            // An excluded subtree can already have made the second move with
            // its enclosing directory. Never move it out of the live tree again.
            let arrived = m.to.strip_prefix(&self.stage).is_ok_and(|rel| owned::is_same(&self.dest.join(rel), m.id));
            if !arrived && !owned::is_same(&m.to, m.id) {
                if !owned::is_same(&m.from, m.id) || m.from.ancestors().skip(1).chain(m.to.ancestors().skip(1)).any(fsx::is_link) {
                    return Err(Reason::Recovery);
                }
                fsx::rename_new(&m.from, &m.to)?;
                sync_dir(m.from.parent().ok_or(Reason::Disk)?)?;
                sync_dir(m.to.parent().ok_or(Reason::Disk)?)?;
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
    pub fn finish(&self, b: &mut Book) -> Result<()> {
        let p = b.pairs.entry(self.key.tag()).or_default();
        if self.conflict {
            p.conflict = Some(self.dest.clone());
        } else if !self.restore_copy {
            p.common = Some(self.revision);
            p.destination = Some(self.dest.clone());
            p.requested = false;
            if let Some(old) = &self.old {
                p.backups.push(old.clone())
            }
        }
        if self.restore_copy {
            p.backups.retain(|v| v.identity != self.staged)
        } else {
            p.partial = None;
        }
        p.issue = None;
        p.restore = Some(self.dest.clone());
        let id = if self.conflict || self.restore_copy { fresh() } else { self.key.id.clone() };
        let mut card = b.remote.get(&self.key.device).and_then(|v| v.iter().find(|c| c.id == self.key.id)).ok_or(Reason::Recovery)?.clone();
        card.id = id.clone();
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

fn preserve(now: &Path, saved: &Path, stage: &Path, moves: &mut Vec<Move>) -> Result<()> {
    for e in fs::read_dir(now)? {
        let e = e?;
        let name = e.file_name();
        let dir = e.file_type()?.is_dir();
        if templates::left_out(name.to_str().ok_or(Reason::Name)?, 2, dir, Default::default(), true) {
            if !stage.is_dir() || fsx::is_link(stage) {
                return Err(Reason::Changed);
            }
            moves.push(Move { from: saved.join(&name), to: stage.join(name), id: owned::id_of(&e.path())? });
        } else if fsx::is_link(&e.path()) {
            return Err(Reason::Link);
        } else if dir {
            preserve(&e.path(), &saved.join(&name), &stage.join(name), moves)?
        }
    }
    Ok(())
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
