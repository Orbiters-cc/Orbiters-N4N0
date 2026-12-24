//! A durable intent precedes all renames. No replacement rename is allowed.
//! Replay identifies a finished move by the destination object's volume and id.
//! The existing root and Temp/UnityLockfile stay in place for an update.
use super::*;
use owned::FileId;

#[derive(Clone, Serialize, Deserialize)]
pub struct Backup {
    #[serde(default)]
    pub uuid: Option<String>,
    pub path: PathBuf,
    pub identity: FileId,
    pub time: u64,
    #[serde(default)]
    pub observed: u64,
    #[serde(default)]
    pub generation: u64,
    #[serde(default)]
    pub brought: bool,
    #[serde(default)]
    pub decision: bool,
    pub bytes: u64,
    pub revision: Id,
    pub portable: BTreeMap<String, String>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Move {
    from: PathBuf,
    to: PathBuf,
    id: FileId,
    // Out and back via a private slot, even on a case-insensitive disk.
    #[serde(default)]
    case_out: Option<PathBuf>,
    #[serde(default)]
    case_in: bool,
    hash: Option<Id>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Job {
    #[serde(default)]
    uuid: Option<String>,
    pub key: Key,
    pub dest: PathBuf,
    pub stage: PathBuf,
    pub revision: Id,
    pub conflict: bool,
    /// Updating an untouched sibling uses its folder, never the main project's.
    #[serde(default)]
    pub refresh: Option<String>,
    pub restore_copy: bool,
    #[serde(default)]
    pub version: Option<Version>,
    #[serde(default)]
    pub changes: Option<Changes>,
    #[serde(default)]
    pub files_only: bool,
    pub old: Option<Backup>,
    root: FileId,
    pub staged: FileId,
    moves: Vec<Move>,
    pub rollback: bool,
    pub package_conflict: Option<String>,
}
static HELD: Mutex<BTreeMap<PathBuf, fs::File>> = Mutex::new(BTreeMap::new());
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
        let moves = vec![Move { from: part.path.clone(), to: dest.clone(), id: part.folder, case_out: None, case_in: false, hash: None }];
        Ok(Self {
            key,
            dest,
            uuid: part.uuid.clone(),
            stage: part.path.clone(),
            revision: part.revision,
            conflict,
            restore_copy,
            refresh: None,
            old: None,
            root: part.folder,
            staged: part.folder,
            moves,
            files_only: false,
            version: None,
            changes: None,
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
            uuid: scan::volume(&path),
            identity: owned::id_of(&path)?,
            path,
            time: discovery::now(),
            observed: 0,
            generation: 0,
            brought: false,
            decision: false,
            bytes: diff.retained,
            revision: folder.card.revision,
            portable: BTreeMap::new(),
        };
        let moves = Self::plan_moves(dest, part, cache, entries, diff, &mut old).inspect_err(|_| old.discard_unused())?;
        Ok(Self {
            key,
            dest: dest.clone(),
            uuid: part.uuid.clone(),
            stage: part.path.clone(),
            revision: part.revision,
            conflict: false,
            refresh: None,
            restore_copy: false,
            old: Some(old),
            root: folder.identity,
            staged: part.folder,
            moves,
            files_only: false,
            version: None,
            changes: None,
            rollback: false,
            package_conflict: None,
        })
    }

    // Planning can fail if a local file disappears before the lock.
    // No files have left the project yet. Only this plan's generated
    // manifests and empty directory slots can be discarded.
    fn plan_moves(dest: &Path, part: &Partial, cache: &[scan::Source], entries: &[Entry], diff: &Difference, old: &mut Backup) -> Result<Vec<Move>> {
        let mut moves = Vec::new();
        // Empty directories get individual slots, separate from the retained files.
        // Children leave before their parents. New parents arrive before children.
        let mut leaving = HashSet::new();
        let mut departing_dirs = HashSet::new();
        let dirs: BTreeMap<_, _> = diff.incoming.iter().map(|&i| &entries[i]).filter(|e| e.dir).map(|e| (e.file.rel.to_uppercase(), &e.file.rel)).collect();
        let mut slots = BTreeMap::new();
        for &i in diff.removed.iter().rev() {
            let src = &cache[i];
            let entry = &src.entry;
            let rel = &entry.file.rel;
            let from = scan::disk_path(dest, rel, cache);
            let case_out = if entry.dir { dirs.get(&rel.to_uppercase()).map(|r| scan::disk_path(dest, r, cache)) } else { None };
            if entry.dir && case_out.is_none() {
                // A directory containing an excluded child remains in place.
                // A subsequent attempt to install a file here must fail closed.
                let mut keep = false;
                for child in fs::read_dir(&from)? {
                    let child = child?;
                    if !leaving.contains(&child.path()) && !metadata(&child) {
                        keep = true;
                        break;
                    }
                }
                if keep {
                    continue;
                }
            }
            leaving.insert(from.clone());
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
            let id = owned::id_of(&from)?;
            if entry.dir {
                departing_dirs.insert(id);
            }
            if let Some(target) = &case_out {
                slots.insert(target.clone(), (to.clone(), id));
            }
            moves.push(Move { id, from, to, hash, case_out, case_in: false });
        }
        for &i in &diff.incoming {
            let entry = &entries[i];
            let rel = &entry.file.rel;
            let target = scan::disk_path(dest, rel, cache);
            if let Some((from, id)) = slots.remove(&target) {
                moves.push(Move { from, to: target, id, case_out: None, case_in: true, hash: None });
                continue;
            }
            if entry.dir && target.is_dir() && !fsx::is_link(&target) && !departing_dirs.contains(&owned::id_of(&target)?) {
                continue;
            }
            let from = if entry.dir {
                let p = old.path.join(fresh());
                fs::create_dir(&p)?;
                p
            } else {
                part.path.join(rel)
            };
            let hash = if entry.dir { None } else { Some(entry.file.hash) };
            moves.push(Move { id: owned::id_of(&from)?, from, to: target, hash, case_out: None, case_in: false });
        }
        // Pair replacements. Keep the original child-before-parent and
        // parent-before-child order for structural changes.
        let mut removed = BTreeMap::new();
        let mut added = Vec::new();
        for m in moves {
            if m.from.starts_with(dest) {
                removed.insert(m.from.clone(), m);
            } else {
                added.push(m);
            }
        }
        let mut swaps = Vec::new();
        let mut tail = Vec::new();
        for m in added {
            if m.hash.is_some() && removed.get(&m.to).is_some_and(|v| v.hash.is_some()) {
                swaps.push((removed.remove(&m.to).unwrap(), m));
            } else {
                tail.push(m);
            }
        }
        swaps.sort_by_cached_key(|(old, _)| {
            let name = old.from.to_string_lossy();
            (name.strip_suffix(".meta").unwrap_or(&name).to_owned(), name.ends_with(".meta"))
        });
        let mut moves: Vec<_> = swaps.into_iter().flat_map(|(a, b)| [a, b]).collect();
        moves.extend(removed.into_values().rev());
        moves.extend(tail);
        sync_dir(&old.path)?;
        Ok(moves)
    }

    pub fn use_local(&mut self, portable: &Path, local: PathBuf, hash: Id) -> Result<()> {
        let movement = self.moves.iter_mut().find(|m| m.from == portable).ok_or(Reason::Recovery)?;
        movement.id = owned::id_of(&local)?;
        movement.hash = Some(hash);
        movement.from = local;
        Ok(())
    }

    /// All renames are on one volume. Refresh transient device numbers
    /// only after checking the persistent volume identifier.
    pub fn locate(&mut self) -> Result<()> {
        let path = if self.stage.exists() { &self.stage } else { &self.dest };
        let volume = mounted(path, &self.uuid, self.staged)?.volume;
        self.staged.volume = volume;
        self.root.volume = volume;
        for m in &mut self.moves {
            m.id.volume = volume;
        }
        if let Some(old) = &mut self.old {
            old.identity.volume = volume;
            if !owned::is_same(&self.dest, self.root) {
                let found = fs::read_dir(old.path.parent().ok_or(Reason::Recovery)?)?
                    .flatten()
                    .map(|e| e.path())
                    .find(|p| owned::is_same(p, self.root))
                    .ok_or(Reason::Recovery)?;
                for m in &mut self.moves {
                    for p in [&mut m.from, &mut m.to].into_iter().chain(m.case_out.iter_mut()) {
                        if let Ok(rel) = p.strip_prefix(&self.dest) {
                            *p = found.join(rel);
                        }
                    }
                }
                self.dest = found;
            }
        }
        Ok(())
    }

    pub fn rescue(&self) -> Result<PathBuf> {
        // Each move is idempotent even if the command is interrupted. Never
        // move a replacement folder that has taken a private staging name.
        let parent = self.stage.parent().ok_or(Reason::Recovery)?;
        let suffix = self.stage.file_name().and_then(|n| n.to_str()).and_then(|s| s.strip_prefix(".orbiters-")).ok_or(Reason::Recovery)?;
        let dest = parent.join(format!("Recovered files {suffix}"));
        if dest.ancestors().any(fsx::is_link) {
            return Err(Reason::Link);
        }
        if !dest.try_exists()? {
            fs::create_dir(&dest)?;
        }
        let rescue = |path: &Path, id: FileId, label: &str| -> Result<()> {
            let at = dest.join(label);
            if path.try_exists()? {
                mounted(path, &self.uuid, id)?;
                rename(path, &at)?;
            }
            mounted(&at, &self.uuid, id)?;
            reveal(&at)?;
            Ok(())
        };
        if let Some(old) = &self.old {
            rescue(&old.path, old.identity, "Previous")?;
        }
        rescue(&self.stage, self.staged, "Incoming")?;
        sync_dir(&dest)?;
        sync_dir(parent)?;
        HELD.locked().remove(&self.stage);
        Ok(dest)
    }

    pub fn discard_unused(&self) {
        if let Some(old) = &self.old {
            old.discard_unused();
        }
    }

    pub fn untouched(&self) -> bool {
        self.old.as_ref().is_some_and(|old| owned::is_same(&old.path, old.identity) && old.empty_except_generated(&old.path))
            && owned::is_same(&self.dest, self.root)
            && owned::is_same(&self.stage, self.staged)
            && self.moves.iter().all(|m| {
                if m.from.starts_with(&self.dest) {
                    // A retained file with a different id is evidence of a move too.
                    matches!(fs::symlink_metadata(&m.to),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
                } else {
                    !m.arrived()
                }
            })
    }

    pub fn apply(&self, between: impl Fn(usize) -> Result<()>, mark_rollback: impl FnOnce() -> Result<()>) -> Result<()> {
        // A temporary lock failure during rollback must not let Unity open
        // a half-installed tree while this process retries the journal.

        let Some(old) = &self.old else { return self.install(between, mark_rollback) };
        if !owned::is_same(&old.path, old.identity) || !owned::is_same(&self.dest, self.root) || !owned::is_same(&self.stage, self.staged) {
            return Err(Reason::Recovery);
        }
        let _packages = scan::package_lock(&self.dest)?;
        let held = HELD.locked().remove(&self.stage);
        let lock = if let Some(file) = held {
            file
        } else {
            scan::closed(&self.dest)?;
            for rel in ["Temp", "Temp/UnityLockfile"] {
                if fsx::is_link(&self.dest.join(rel)) {
                    return Err(Reason::Link);
                }
            }
            orbiters_projects::storage::sync_lock(&self.dest).map_err(|_| Reason::UnityOpen)?
        };
        let result = self.install(between, mark_rollback);
        if result.is_err() && !self.untouched() {
            HELD.locked().insert(self.stage.clone(), lock);
        }
        result
    }
    fn install(&self, between: impl Fn(usize) -> Result<()>, mark_rollback: impl FnOnce() -> Result<()>) -> Result<()> {
        if self.rollback {
            return self.undo(&between);
        }
        // The last move committed, but the book may not have been written.
        // Never hash and undo work saved after that commit.
        if self.old.is_some()
            && !self.moves.is_empty()
            && self.moves.iter().all(|m| {
                m.arrived()
                    || (m.hash.is_some()
                        && m.to.starts_with(&self.dest)
                        && matches!(fs::symlink_metadata(&m.from),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
                        && m.to.is_file()
                        && !m.to.ancestors().any(fsx::is_link))
            })
        {
            return self.flush();
        }
        between(0)?;
        let fresh = self.untouched();
        if fresh {
            let mut parents = HashSet::new();
            for m in &self.moves {
                if m.case_in {
                    continue;
                }
                if !owned::is_same(&m.from, m.id) {
                    return Err(Reason::Changed);
                }
                for p in [&m.from, &m.to] {
                    if p.ancestors().any(fsx::is_link) {
                        return Err(Reason::Link);
                    }
                    let dir = p.ancestors().skip(1).find(|a| a.is_dir()).ok_or(Reason::Busy)?;
                    if parents.insert(dir) {
                        access(dir, true)?;
                    }
                }
                access(&m.from, false)?;
                m.check_hash(&m.from)?;
            }
        }
        let install = || -> Result<()> {
            for (i, m) in self.moves.iter().enumerate() {
                if !m.arrived() {
                    if !owned::is_same(&m.from, m.id) {
                        return Err(Reason::Changed);
                    }
                    // Verify staged bytes before taking the old name away.
                    if self.old.is_some() && (!fresh || m.from.starts_with(&self.dest) || m.hash.is_none()) {
                        m.check(&m.from)?
                    }
                    rename(&m.from, &m.to)?;
                    #[cfg(test)]
                    record_gap(m, &self.dest);
                    #[cfg(test)]
                    kill_point();
                }
                between(i + 1)?;
            }
            if self.old.is_some() {
                for m in &self.moves {
                    if !m.arrived() {
                        return Err(Reason::Changed);
                    }
                    m.check_hash(&m.to)?;
                }
            }
            self.flush()
        };
        if let Err(e) = install() {
            if self.old.is_none() || self.untouched() {
                return Err(e);
            }
            let marked = mark_rollback();
            let result = self.undo(&between);
            marked?;
            return if result == Err(Reason::Changed) { Err(e) } else { result };
        }
        #[cfg(windows)]
        if self.old.is_none() {
            use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_NORMAL};
            let name = wide(&self.dest);
            // SAFETY: the published directory still has its staging identity.
            if !owned::is_same(&self.dest, self.staged) || unsafe { SetFileAttributesW(name.as_ptr(), FILE_ATTRIBUTE_NORMAL) } == 0 {
                return Err(Reason::Disk);
            }
        }
        Ok(())
    }
    fn flush(&self) -> Result<()> {
        let mut dirs = HashSet::new();
        for m in &self.moves {
            for dir in [m.from.parent(), m.to.parent()].into_iter().flatten() {
                if dirs.insert(dir) && dir.is_dir() {
                    sync_dir(dir)?
                }
            }
        }
        Ok(())
    }
    fn undo(&self, between: &impl Fn(usize) -> Result<()>) -> Result<()> {
        let mut saved = false;
        for (i, m) in self.moves.iter().rev().enumerate() {
            if !owned::is_same(&m.to, m.id) || m.case_in && !m.arrived() {
                continue;
            }
            if m.to.starts_with(&self.dest) && m.check(&m.to).is_err() {
                preserve(&m.to)?;
                saved = true;
            } else {
                if m.from.try_exists()? {
                    preserve(&m.from)?;
                    saved = true;
                }
                rename(&m.to, &m.from).map_err(|_| Reason::Recovery)?;
                #[cfg(test)]
                kill_point();
            }
            between(self.moves.len() + i + 1)?;
        }
        self.flush()?;
        Err(if saved { Reason::SavedBeside } else { Reason::Changed })
    }

    #[cfg(test)]
    pub fn steps(&self) -> usize {
        self.moves.len()
    }

    pub fn finish(&self, b: &mut Book) -> Result<()> {
        if b.calendar.last == 0 {
            b.calendar.last = discovery::now();
        }
        let p = b.pairs.entry(self.key.tag()).or_default();
        if self.conflict {
            b.siblings.retain(|_, path| path != &self.dest);
            b.siblings.insert(sibling(&self.key.id, self.revision), self.dest.clone());
            p.conflict_version = self.version.clone();
            p.shown_revision = Some(self.revision);
            p.conflict = Some(self.dest.clone());
            p.package_conflict = self.package_conflict.clone();
        } else if !self.restore_copy {
            if self.old.is_none() {
                b.parent.insert(self.key.id.clone(), self.key.device.clone());
            }
            if let Some(delta) = &self.changes {
                b.changes.insert(self.key.id.clone(), delta.clone());
            }
            p.saved.clear();
            p.required = None;
            p.free = None;
            p.resolving_base = None;
            p.approved = None;
            p.confirm = None;
            p.common = Some(self.revision);
            p.cancel_choice();
            p.destination = Some(self.dest.clone());
            p.requested = false;
        }
        if let Some(old) = &self.old {
            let mut old = old.clone();
            old.generation = b.generation + 1;
            p.backups.push(old)
        }
        if self.restore_copy {
            if let Some(path) = p.previous().map(|v| v.path.clone()) {
                if let Some(old) = p.backups.iter_mut().find(|v| v.path == path) {
                    old.brought = true;
                }
            }
            p.recovered = Some(self.dest.clone());
            p.retained_files_only = self.files_only;
            p.recovery_error = None;
            if self.files_only {
                b.journal = None;
                return Ok(());
            }
        } else {
            p.partial = None;
        }
        p.issue = None;
        p.restore = Some(self.dest.clone());
        let id = if let Some(id) = &self.refresh {
            id.clone()
        } else if self.conflict || self.restore_copy {
            fresh()
        } else {
            self.key.id.clone()
        };
        if self.conflict && self.package_conflict.is_none() {
            b.open_copies.entry(self.key.id.clone()).or_default().insert(id.clone(), self.revision);
        }
        let mut card = b.remote.get(&self.key.device).and_then(|v| v.iter().find(|c| c.id == self.key.id)).ok_or(Reason::Recovery)?.clone();
        if self.conflict || self.restore_copy {
            card.version = Version::default();
        } else if let Some(version) = &self.version {
            // A newer listing may have arrived while this job waited on a lock.
            card.version = version.clone();
        }
        card.id = id.clone();
        card.revision = self.revision;
        card.common = None;
        card.stopped = false;
        card.error = Some(Reason::Restore);
        let mut f = Folder {
            anchor: scan::anchor(&self.dest),
            path: self.dest.clone(),
            identity: self.root,
            card,
            cache: String::new(),
            count: 0,
            outside: false,
            incarnation: fresh(),
            registered: true,
        };
        if let Some(prev) = b.local.get(&id) {
            f.incarnation = prev.incarnation.clone();
            f.cache = prev.cache.clone();
            f.count = prev.count
        }
        b.local.insert(id, f);
        b.generation = b.generation.wrapping_add(1);
        b.journal = None;
        Ok(())
    }
}

impl Backup {
    fn discard_unused(&self) {
        if self.empty_except_generated(&self.path) {
            let _ = discard(&self.path, self.identity);
        }
    }

    // Refuse to discard even an unrecognized file in a retained tree. The
    // portable manifest variants are the only files made before any moves.
    fn empty_except_generated(&self, dir: &Path) -> bool {
        let Ok(entries) = fs::read_dir(dir) else { return false };
        entries.into_iter().all(|e| {
            let Ok(e) = e else { return false };
            let path = e.path();
            if fsx::is_link(&path) {
                return false;
            }
            if path.is_dir() {
                return self.empty_except_generated(&path);
            }
            self.portable.values().any(|name| self.path.join(name) == path)
        })
    }
}

fn metadata(child: &fs::DirEntry) -> bool {
    templates::device_metadata(&child.file_name().to_string_lossy())
        && child.file_type().is_ok_and(|t| t.is_file() || t.is_dir())
        && !fsx::is_link(&child.path())
}

impl Move {
    fn arrived(&self) -> bool {
        let exact = |p: &Path| {
            if !owned::is_same(p, self.id) {
                return false;
            }
            use unicode_normalization::UnicodeNormalization;
            let mut here = p;
            // A lookup by id alone also succeeds for the old spelling.
            while let (Some(parent), Some(name)) = (here.parent(), here.file_name()) {
                if !fs::read_dir(parent)
                    .is_ok_and(|mut dir| dir.any(|e| e.is_ok_and(|e| e.file_name().to_string_lossy().nfc().eq(name.to_string_lossy().nfc()))))
                {
                    return false;
                }
                here = parent;
                if here.file_name().is_none_or(|s| s == "Assets" || s == "Packages" || s == "ProjectSettings") {
                    break;
                }
            }
            true
        };
        if self.case_in {
            return exact(&self.to);
        }
        owned::is_same(&self.to, self.id) || self.case_out.as_deref().is_some_and(exact)
    }
    fn check(&self, path: &Path) -> Result<()> {
        self.check_hash(path)?;
        if self.hash.is_none() && !self.case_in && self.case_out.is_none() && fs::read_dir(path)?.any(|e| !e.is_ok_and(|child| metadata(&child))) {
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
    #[cfg(windows)]
    let result = move_windows(from, to, false);
    #[cfg(not(windows))]
    let result = fsx::rename_new(from, to);
    result.map_err(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { Reason::Changed } else { e.into() })?;
    Ok(())
}

#[cfg(windows)]
fn retry<T>(mut op: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    for _ in 0..10 {
        match op() {
            Err(e) if matches!(e.raw_os_error(), Some(32 | 33)) => std::thread::sleep(Duration::from_millis(100)),
            other => return other,
        }
    }
    op()
}

/// A path for Windows' own calls: with its end, and past 260 characters in the spelling that has no such limit.
#[cfg(windows)]
pub fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    let mut text: Vec<u16> = path.as_os_str().encode_wide().collect();
    if text.len() >= 240 && text.get(1) == Some(&(b':' as u16)) {
        text.iter_mut().filter(|c| **c == b'/' as u16).for_each(|c| *c = b'\\' as u16);
        text.splice(0..0, r"\\?\".encode_utf16());
    }
    text.push(0);
    text
}

/// A durable rename of the sealed record must precede every project move.
/// Require write-through on both volumes, including the final project move.
#[cfg(windows)]
pub fn move_windows(from: &Path, to: &Path, replace: bool) -> std::io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::*;
    let (a, b) = (wide(from), wide(to));
    let flags = MOVEFILE_WRITE_THROUGH | if replace { MOVEFILE_REPLACE_EXISTING } else { 0 };
    retry(|| {
        // SAFETY: both UTF-16 buffers are terminated and alive until return.
        if unsafe { MoveFileExW(a.as_ptr(), b.as_ptr(), flags) } == 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    })
}

fn reveal(_path: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_NORMAL};
        let name = wide(_path);
        // SAFETY: name is a live NUL terminated buffer.
        if unsafe { SetFileAttributesW(name.as_ptr(), FILE_ATTRIBUTE_NORMAL) } == 0 {
            return Err(Reason::Disk);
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
        use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN};
        let name = wide(&path);
        // SAFETY: NUL terminated, held until SetFileAttributesW returns.
        if unsafe { SetFileAttributesW(name.as_ptr(), FILE_ATTRIBUTE_HIDDEN) } == 0 {
            return Err(Reason::Disk);
        }
    }
    sync_dir(parent)?;
    Ok(path)
}

pub fn mounted(path: &Path, uuid: &Option<String>, mut id: FileId) -> Result<FileId> {
    if let Some(expected) = uuid {
        if scan::volume(path).as_ref() != Some(expected) {
            return Err(Reason::Recovery);
        }
        id.volume = owned::id_of(path)?.volume;
    }
    if !owned::is_same(path, id) {
        return Err(Reason::Recovery);
    }
    Ok(id)
}

pub fn discard(path: &Path, id: FileId) -> Result<()> {
    if !owned::is_same(path, id) || !path.file_name().is_some_and(|s| s.to_string_lossy().starts_with(".orbiters-")) || path.ancestors().any(fsx::is_link) {
        return Err(Reason::Recovery);
    }
    fs::remove_dir_all(path)?;
    Ok(())
}
// Include time while Orbiters was closed. A jump across days must
// persist for an hour of monotonic time before it can expire any data.
// Rolling the clock back during that hour discards the suspect interval.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Calendar {
    last: u64,
    gap: u64,
    stable: u64,
}

impl Calendar {
    pub fn advance(&mut self, now: u64, observed: Duration) -> Duration {
        let last = std::mem::replace(&mut self.last, now);
        let elapsed = observed.as_secs();
        if last == 0 || now < last {
            self.gap = 0;
            self.stable = 0;
            return observed;
        }
        let wall = now - last;
        // A daily visit (including a daylight saving transition) counts
        // normally. Confirm longer gaps after an hour across visits.
        if self.gap != 0 {
            self.stable = self.stable.saturating_add(elapsed);
        }
        let credit = if self.stable >= 3600 {
            self.stable = 0;
            std::mem::take(&mut self.gap)
        } else {
            0
        };
        let current = if wall > elapsed.saturating_add(25 * 3600) {
            self.gap = self.gap.saturating_add(wall - elapsed);
            elapsed
        } else {
            wall.max(elapsed)
        };
        Duration::from_secs(current.saturating_add(credit))
    }
}
pub fn expire(b: &mut Book, elapsed: Duration) -> Duration {
    let calendar = b.calendar.advance(discovery::now(), elapsed);
    b.changes.retain(|_, delta| {
        delta.elapsed = delta.elapsed.saturating_add(elapsed.as_secs());
        delta.elapsed < 86400
    });
    let mut newest = BTreeMap::new();
    for (tag, pair) in &b.pairs {
        let Some((_, id)) = tag.split_once('.') else { continue };
        for backup in &pair.backups {
            let at = newest.entry(id.to_owned()).or_insert(0);
            *at = backup.generation.max(*at);
        }
    }
    for (tag, pair) in &mut b.pairs {
        let Some((_, id)) = tag.split_once('.') else { continue };
        pair.backups.retain_mut(|v| {
            let age = discovery::now().saturating_sub(v.time);
            v.observed = v.observed.saturating_add(elapsed.as_secs()).max(v.observed.saturating_add(calendar.as_secs()).min(age));
            v.decision
                || newest.get(id) == Some(&v.generation)
                || v.observed < 7 * 86400
                || mounted(&v.path, &v.uuid, v.identity).and_then(|id| discard(&v.path, id)).is_err()
        });
    }
    calendar
}

fn preserve(path: &Path) -> Result<()> {
    let name = path.file_name().ok_or(Reason::Recovery)?.to_string_lossy();
    let mut parent = path.parent().ok_or(Reason::Recovery)?;
    let suffix = format!(" (saved {})", &fresh()[..8]);
    while parent.to_string_lossy().encode_utf16().count() + suffix.len() + 2 >= 260 {
        parent = parent.parent().ok_or(Reason::Name)?;
    }
    let mut stem: String = name.chars().take(40).collect();
    while parent.join(format!("{stem}{suffix}")).to_string_lossy().encode_utf16().count() >= 260 {
        stem.pop().ok_or(Reason::Name)?;
    }
    rename(path, &parent.join(format!("{stem}{suffix}")))?;
    sync_dir(parent)
}

fn access(path: &Path, parent: bool) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::*;
        let rights = if parent { FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY } else { DELETE | FILE_READ_ATTRIBUTES };
        retry(|| fs::OpenOptions::new().access_mode(rights).share_mode(7).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(path))
            .map_err(|_| Reason::Busy)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let f = fs::File::open(path).map_err(|_| Reason::Busy)?;
        if parent {
            let p = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| Reason::Name)?;
            // SAFETY: NUL terminated path, alive for access().
            if f.metadata()?.permissions().readonly() || unsafe { libc::access(p.as_ptr(), libc::W_OK | libc::X_OK) } != 0 {
                return Err(Reason::Busy);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
thread_local! {
    static LAST: std::cell::RefCell<Option<(PathBuf,Instant)>> = const {std::cell::RefCell::new(None)};
    pub static GAPS: std::cell::RefCell<Vec<Duration>> = const {std::cell::RefCell::new(Vec::new())};
}
#[cfg(test)]
fn record_gap(m: &Move, dest: &Path) {
    LAST.with_borrow_mut(|last| {
        if m.from.starts_with(dest) {
            *last = Some((m.from.clone(), Instant::now()));
        } else if let Some((path, time)) = last.take() {
            if m.to == path {
                GAPS.with_borrow_mut(|v| v.push(time.elapsed()));
            }
        }
    });
}

#[cfg(test)]
thread_local! { pub static HOOK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) }; pub static KILL: std::cell::Cell<i32> = const { std::cell::Cell::new(0) }; pub static KILLED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }
#[cfg(test)]
fn kill_point() {
    let n = KILL.get();
    if n > 0 {
        KILL.set(n - 1);
        if n == 1 {
            if let Some(f) = HOOK.take() {
                return f();
            }
            KILLED.set(KILLED.get() + 1);
            std::panic::resume_unwind(Box::new("kill"));
        }
    }
}
