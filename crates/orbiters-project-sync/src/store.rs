//! Sealed records under the device's key. Only headers stay resident. The current
//! manifest doubles as the size, mtime and file identity hash cache.
use super::*;
use orbiters_pictures::{db::Db, hex};
use serde::de::DeserializeOwned;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Card {
    pub id: String,
    pub name: String,
    pub unity: String,
    pub kind: discovery::Kind,
    pub hidden: bool,
    pub modified: u64,
    pub bytes: Option<u64>,
    pub cover: String,
    pub revision: Id,
    pub count: u32,
    pub error: Option<Reason>,
    pub item: Option<String>,
    /// Pair-specific receipt, never published to a third device.
    pub common: Option<Id>,
    pub stopped: bool,
    #[serde(default)]
    pub version: Version,
    #[serde(default)]
    pub restored: bool,
    #[serde(default)]
    pub keeps: bool,
    #[serde(default)]
    pub allocation: Vec<u64>,
    #[serde(default)]
    pub files: u32,
    #[serde(default)]
    pub holders: Vec<String>,
    #[serde(default)]
    pub excluded: Exclusions,
}
impl Card {
    pub fn valid(&self) -> bool {
        self.id.len() == 32
            && self.id.bytes().all(|b| b.is_ascii_hexdigit())
            && self.name.len() <= 255
            && !self.name.contains(['/', '\\'])
            && self.unity.len() <= 80
            && self.cover.len() <= 16384
            && self.item.as_ref().is_none_or(|s| s.len() <= 512)
            && (self.allocation.is_empty() || self.allocation.len() == 13 && self.allocation.iter().all(|n| *n <= 3 * MAX_BYTES))
            && (self.error.is_some() || self.files <= self.count)
            && self.holders.len() <= 256
            && self.holders.iter().all(|id| URL_SAFE_NO_PAD.decode(id).is_ok_and(|v| v.len() == 32))
            && self.version.0.len() <= 256
            && self.version.0.iter().all(|(id, v)| *v > 0 && *v < u64::MAX && URL_SAFE_NO_PAD.decode(id).is_ok_and(|v| v.len() == 32))
            && (self.error.is_some() || self.revision != [0; 32] && !self.version.0.is_empty())
            && self.count as usize <= MAX_FILES
            && (self.error.is_some() || self.bytes.is_some_and(|s| s <= MAX_BYTES) && self.count > 0)
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Folder {
    pub path: PathBuf,
    pub identity: owned::FileId,
    #[serde(default)]
    pub anchor: Option<scan::Anchor>,
    pub card: Card,
    pub cache: String,
    pub count: u32,
    pub registered: bool,
    #[serde(default)]
    pub outside: bool,
    #[serde(default = "fresh")]
    pub incarnation: String,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Pair {
    pub common: Option<Id>,
    pub requested: bool,
    #[serde(default)]
    pub stopped_for_loss: bool,
    #[serde(default)]
    pub restored: bool,
    #[serde(default)]
    pub take: Option<Version>,
    #[serde(default)]
    pub resolve: Option<Version>,
    #[serde(default)]
    pub conflict_version: Option<Version>,
    #[serde(default)]
    pub shown_revision: Option<Id>,
    #[serde(default)]
    pub take_revision: Option<Id>,
    #[serde(default)]
    pub required: Option<u64>,
    #[serde(default)]
    pub free: Option<u64>,
    #[serde(default)]
    pub resolving_base: Option<Id>,
    #[serde(default)]
    pub saved: Vec<String>,
    #[serde(default)]
    pub saved_pending: bool,
    #[serde(default)]
    pub reconnect: Option<PathBuf>,
    #[serde(default)]
    pub confirm: Option<State>,
    #[serde(default)]
    pub approved: Option<(Id, Id)>,
    pub stopped: bool,
    pub conflict: Option<PathBuf>,
    pub package_conflict: Option<String>,
    pub issue: Option<Reason>,
    #[serde(default)]
    pub item: Option<String>,
    pub destination: Option<PathBuf>,
    pub restore: Option<PathBuf>,
    pub partial: Option<Partial>,
    pub backups: Vec<journal::Backup>,
    #[serde(default)]
    pub recovered: Option<PathBuf>,
    #[serde(default)]
    pub retained_files_only: bool,
    #[serde(default)]
    pub recovery_error: Option<Reason>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Partial {
    #[serde(default)]
    pub uuid: Option<String>,
    pub revision: Id,
    pub path: PathBuf,
    pub folder: owned::FileId,
    pub base: Option<Id>,
}
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Book {
    pub local: BTreeMap<String, Folder>,
    pub remote: BTreeMap<String, Vec<Card>>,
    pub pairs: BTreeMap<String, Pair>,
    pub journal: Option<journal::Job>,
    #[serde(default)]
    pub pending: BTreeMap<String, journal::Job>,
    pub generation: u64,
    #[serde(default)]
    pub parent: BTreeMap<String, String>,
    #[serde(default)]
    pub issued: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub highest: BTreeMap<String, u64>,
    #[serde(default)]
    pub siblings: BTreeMap<String, PathBuf>,
    #[serde(default)]
    pub changes: BTreeMap<String, Changes>,
    #[serde(default)]
    pub rescued: std::collections::BTreeSet<String>,
    #[serde(default)]
    pub choice_ended: BTreeMap<String, String>,
    #[serde(default)]
    pub calendar: journal::Calendar,
    /// Folder ids and original revisions of the copies created for a
    /// still-open question. Multiple peers can refer to one copy.
    #[serde(default)]
    pub open_copies: BTreeMap<String, BTreeMap<String, Id>>,
}
pub fn sibling(id: &str, rev: Id) -> String {
    format!("{id}.{}", hex(&rev))
}
#[derive(Default, Serialize, Deserialize, Clone)]
pub struct Changes {
    pub elapsed: u64,
    pub removed: usize,
    pub replaced: usize,
    // Distinct relative paths since approval. true means removed, false
    // replaced. A later removal supersedes a replacement of the same file.
    #[serde(default)]
    pub paths: BTreeMap<String, bool>,
}
impl Key {
    pub(crate) fn tag(&self) -> String {
        format!("{}.{}", self.device, self.id)
    }
}
impl Book {
    pub fn recovering(&self, id: &str) -> bool {
        self.pending.contains_key(id) || self.pending.values().any(|job| job.refresh.as_deref() == Some(id))
    }
    pub fn cards(&self, device: &str) -> Vec<Card> {
        self.local
            .values()
            .filter(|l| !self.rescued.contains(&l.card.id) && (l.registered || self.pending.contains_key(&l.card.id)))
            .map(|l| {
                let mut c = l.card.clone();
                c.holders = self.issued.get(&c.id).cloned().unwrap_or_default();
                if let Some(p) = self.pairs.get(&format!("{device}.{}", c.id)) {
                    c.common = p.common;
                    c.stopped = p.stopped;
                    // The owner kept the outside checkout and received a sibling.
                    // Tell only the paired device why following has paused.
                    if p.conflict.is_some() && p.package_conflict.is_some() {
                        c.stopped = true;
                        c.error = Some(Reason::PackageConflict);
                        c.item = p.package_conflict.clone();
                    }
                }
                c.restored = self.pairs.iter().any(|(tag, p)| tag.ends_with(&c.id) && p.restored);
                if let Some(parent) = self.parent.get(&c.id) {
                    if !c.holders.contains(parent) && c.holders.len() < 256 {
                        c.holders.push(parent.clone());
                    }
                }
                if self.recovering(&c.id) {
                    c.error = Some(Reason::Recovery);
                    c.bytes = None;
                    c.stopped = false;
                }
                c
            })
            .collect()
    }
}
pub struct Store {
    root: PathBuf,
    db: std::sync::OnceLock<Db>,
    key: Id,
    last: Mutex<Option<Id>>,
    swept: Mutex<Option<Instant>>,
    #[cfg(test)]
    pub written: std::sync::atomic::AtomicU64,
}
impl Store {
    pub fn new(host: &Host) -> Self {
        Self::at(host.data.clone(), host.key)
    }
    pub fn at(root: PathBuf, key: Id) -> Self {
        Self {
            root,
            db: Default::default(),
            key,
            last: Mutex::default(),
            swept: Mutex::default(),
            #[cfg(test)]
            written: Default::default(),
        }
    }
    fn db(&self) -> &Db {
        self.db.get_or_init(|| Db::in_memory(&self.key))
    }
    pub fn write<T: Serialize + ?Sized>(&self, name: &str, value: &T) -> Result<()> {
        let bytes = postcard::to_stdvec(value)?;
        self.raw(name, &bytes)
    }
    fn raw(&self, name: &str, b: &[u8]) -> Result<()> {
        let data = self.db().seal("projects", name.as_bytes(), b);
        if data.is_empty() {
            return Err(Reason::Disk);
        }
        #[cfg(test)]
        self.written.fetch_add(data.len() as u64, std::sync::atomic::Ordering::Relaxed);
        #[cfg(not(windows))]
        fsx::write_atomic(&self.root.join(name), &data)?;
        #[cfg(windows)]
        {
            use std::io::Write;
            fs::create_dir_all(&self.root)?;
            let temp = self.root.join(fresh());
            let mut output = fs::File::create_new(&temp)?;
            output.write_all(&data)?;
            output.sync_all()?;
            drop(output);
            journal::move_windows(&temp, &self.root.join(name), true)?;
        }
        sync_dir(&self.root)
    }
    fn bytes(&self, name: &str) -> Result<Vec<u8>> {
        let bytes = fs::read(self.root.join(name))?;
        self.db().unseal("projects", name.as_bytes(), &bytes).ok_or(Reason::Recovery)
    }
    pub fn read<T: DeserializeOwned>(&self, name: &str) -> Result<T> {
        Ok(postcard::from_bytes(&self.bytes(name)?)?)
    }
    pub fn load(&self) -> Result<Book> {
        if !self.root.join("book").try_exists()? {
            return Ok(Book::default());
        }
        // FileId omits a zero birth stamp in serde. Use a self-describing format here.
        serde_json::from_slice(&self.bytes("book")?).map_err(|_| Reason::Recovery)
    }
    pub fn save(&self, b: &Book) -> Result<()> {
        let bytes = serde_json::to_vec(b).map_err(|_| Reason::Disk)?;
        let hash = *blake3::hash(&bytes).as_bytes();
        let mut last = self.last.locked();
        if *last != Some(hash) {
            // Only a pending rename needs local recovery without an account.
            // Seal the opening key to this OS user before committing the intent.
            #[cfg(not(test))]
            let capsule = self.root.join("recovery");
            #[cfg(not(test))]
            let pending = b.journal.is_some() || !b.pending.is_empty();
            #[cfg(not(test))]
            if pending && !capsule.try_exists()? {
                orbiters_core::sealed::write(&capsule, &self.key, RECOVERY).map_err(|_| Reason::Disk)?;
                #[cfg(windows)]
                fs::OpenOptions::new().write(true).open(&capsule)?.sync_all()?;
            }
            self.raw("book", &bytes)?;
            #[cfg(not(test))]
            if !pending {
                let _ = fs::remove_file(capsule);
            }
            *last = Some(hash);
        }
        Ok(())
    }
    pub fn page(&self, folder: &Folder, page: usize) -> Result<Vec<scan::Source>> {
        if page >= (folder.count as usize).div_ceil(PAGE) {
            return Err(Reason::Invalid);
        }
        let pages: Vec<String> = self.read(&folder.cache)?;
        self.read(pages.get(page).ok_or(Reason::Recovery)?)
    }
    pub fn sources(&self, folder: &Folder) -> Result<Vec<scan::Source>> {
        let mut v = Vec::with_capacity(folder.count as usize);
        if folder.count == 0 {
            return Ok(v);
        }
        for id in self.read::<Vec<String>>(&folder.cache)? {
            v.extend(self.read::<Vec<scan::Source>>(&id)?)
        }
        if v.len() != folder.count as usize {
            return Err(Reason::Recovery);
        }
        Ok(v)
    }
    // A changed file invalidates its page, never all the other sealed pages.
    fn immutable<T: Serialize + ?Sized>(&self, value: &T) -> Result<String> {
        let bytes = postcard::to_stdvec(value)?;
        let name = hex(blake3::keyed_hash(&self.key, &bytes).as_bytes());
        if !self.root.join(&name).is_file() {
            self.raw(&name, &bytes)?;
        }
        Ok(name)
    }
    pub fn publish(&self, set: &[scan::Source], folder: &mut Folder) -> Result<()> {
        let pages = set.chunks(PAGE).map(|p| self.immutable(p)).collect::<Result<Vec<_>>>()?;
        let cache = self.immutable(&pages)?;
        let revision = digest_entries(set.iter().map(|s| &s.entry));
        if !self.known(revision) {
            let pages = set
                .chunks(PAGE)
                .map(|p| {
                    let entries: Vec<_> = p.iter().map(|s| &s.entry).collect();
                    self.immutable(&entries)
                })
                .collect::<Result<Vec<_>>>()?;
            self.write(&hex(&revision), &pages)?;
        }
        // No changes to the advertised header until both sets of immutable
        // pages and both indices are durable.
        let library = folder.path.join("Library");
        folder.outside = set.iter().any(|s| s.made.is_none() && !s.entry.dir && (!s.path.starts_with(&folder.path) || s.path.starts_with(&library)));
        folder.cache = cache;
        folder.count = set.len() as u32;
        let card = &mut folder.card;
        card.revision = revision;
        card.count = folder.count;
        let mut need = size::Need::default();
        for src in set {
            if src.entry.dir {
                need.folder()
            } else {
                need.file(src.entry.file.size)
            }
        }
        card.files = need.files as u32;
        card.allocation = (0..13).map(|i| need.room(512 << i)).collect();
        card.modified = set.iter().map(|s| s.modified()).max().unwrap_or_default();
        card.bytes = Some(set.iter().map(|s| s.entry.file.size).sum());
        card.error = None;
        card.item = None;
        Ok(())
    }
    pub fn keep(&self, id: Id, entries: &[Entry]) -> Result<()> {
        if self.known(id) {
            return Ok(());
        }
        let pages = entries.chunks(PAGE).map(|p| self.immutable(p)).collect::<Result<Vec<_>>>()?;
        self.write(&hex(&id), &pages)
    }
    pub fn manifest(&self, id: Id) -> Result<Vec<Entry>> {
        let mut entries = Vec::new();
        for name in self.read::<Vec<String>>(&hex(&id))? {
            entries.extend(self.read::<Vec<Entry>>(&name)?);
        }
        if digest(&entries) != id {
            return Err(Reason::Recovery);
        }
        Ok(entries)
    }
    pub fn known(&self, id: Id) -> bool {
        self.root.join(hex(&id)).is_file()
    }
    pub fn sweep(&self, b: &Book) {
        let mut last = self.swept.locked();
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(1800)) {
            return;
        }
        *last = Some(Instant::now());
        let mut keep: HashSet<_> = b.local.values().map(|l| hex(&l.card.revision)).collect();
        keep.extend(b.pairs.values().filter_map(|p| p.common.as_ref().map(hex)));
        keep.extend(b.local.values().map(|l| l.cache.clone()));
        keep.extend(b.pairs.values().flat_map(|p| p.backups.iter().map(|old| hex(&old.revision))));
        for name in keep.clone() {
            if name.is_empty() || !self.root.join(&name).is_file() {
                continue;
            }
            let Ok(pages) = self.read::<Vec<String>>(&name) else { return };
            keep.extend(pages);
        }
        if let Ok(files) = fs::read_dir(&self.root) {
            for f in files.flatten() {
                let name = f.file_name().to_string_lossy().into_owned();
                let prefix = name.split('-').next().unwrap_or_default();
                if (prefix.len() == 32 || prefix.len() == 64)
                    && prefix.bytes().all(|c| c.is_ascii_hexdigit())
                    && !keep.contains(prefix)
                    && f.metadata().and_then(|m| m.modified()).ok().and_then(|m| m.elapsed().ok()).is_some_and(|age| age.as_secs() > 86400)
                {
                    let _ = fs::remove_file(f.path());
                }
            }
        }
    }
}
pub fn sync_dir(_path: &Path) -> Result<()> {
    #[cfg(unix)]
    fs::File::open(_path)?.sync_all()?;
    Ok(())
}

#[cfg(not(test))]
const RECOVERY: &[u8] = b"Orbiters project recovery v1";

/// No network, gallery, account, lease or device preference is involved.
/// Registration of a newly placed project can wait for its account worker.
#[cfg(not(test))]
pub fn recover_at_start(root: &Path) -> Result<()> {
    let capsule = root.join("recovery");
    if !capsule.try_exists()? {
        return Ok(());
    }
    if root.ancestors().any(fsx::is_link) || fsx::is_link(&capsule) {
        return Err(Reason::Link);
    }
    let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(root.join("worker.lock"))?;
    match lock.try_lock() {
        Ok(()) => (),
        // The account worker owning this lock replays before its next turn.
        Err(fs::TryLockError::WouldBlock) => return Ok(()),
        Err(fs::TryLockError::Error(e)) => return Err(e.into()),
    }
    if !capsule.try_exists()? {
        return Ok(());
    }
    let key = orbiters_core::sealed::read_authenticated(&capsule, RECOVERY).map_err(|_| Reason::Recovery)?;
    Store::at(root.into(), key).recover_pending()
}
impl Store {
    pub fn recover_pending(&self) -> Result<()> {
        let mut b = self.load()?;
        if let Some(job) = b.journal.take() {
            b.pending.insert(job.key.id.clone(), job);
        }
        for (id, mut job) in b.pending.clone() {
            if let Err(e) = job.locate() {
                b.pairs.entry(job.key.tag()).or_default().issue = Some(e);
                continue;
            }
            if let Some(f) = b.local.get_mut(job.refresh.as_ref().unwrap_or(&id)).filter(|_| job.old.is_some()) {
                f.path = job.dest.clone();
                f.identity = owned::id_of(&job.dest)?;
            }
            b.pending.insert(id.clone(), job.clone());
            if job.old.is_some() && job.untouched() {
                b.pending.remove(&id);
                self.save(&b)?;
                job.discard_unused();
                continue;
            }
            let result = job.apply(
                |_| Ok(()),
                || {
                    b.pending.get_mut(&id).unwrap().rollback = true;
                    self.save(&b)
                },
            );
            match result {
                Ok(()) => {
                    job.finish(&mut b)?;
                    b.pending.remove(&id);
                    self.save(&b)?;
                    if job.old.is_some() {
                        let _ = journal::discard(&job.stage, job.staged);
                    }
                }
                Err(e) => {
                    let pair = b.pairs.entry(job.key.tag()).or_default();
                    pair.issue = Some(e);
                    if e == Reason::SavedBeside {
                        pair.saved_pending = true;
                        pair.recovery_error = Some(e);
                    }
                    if job.untouched() {
                        b.pending.remove(&id);
                        self.save(&b)?;
                        job.discard_unused();
                    }
                }
            }
        }
        self.save(&b)?;
        if b.pending.is_empty() {
            Ok(())
        } else {
            Err(Reason::Recovery)
        }
    }
}

/// A causal clock. Returning to identical bytes is still a new edit.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version(pub BTreeMap<String, u64>);
impl Version {
    // Keep a decision dot across later edits and indirect delivery. A
    // receiving machine may never have seen the conflict that caused it.
    fn decision(device: &str) -> String {
        URL_SAFE_NO_PAD.encode(blake3::hash(format!("decision.{device}").as_bytes()).as_bytes())
    }
    pub fn mark_decision(&mut self, device: &str) {
        self.0.insert(Self::decision(device), self.at(device));
    }
    pub fn new_decision(&self, old: &Self) -> bool {
        self.0.keys().any(|id| {
            let marker = Self::decision(id);
            self.at(&marker) > old.at(&marker)
        })
    }

    pub fn at(&self, id: &str) -> u64 {
        self.0.get(id).copied().unwrap_or_default()
    }
    pub fn includes(&self, other: &Self) -> bool {
        other.0.iter().all(|(id, n)| self.at(id) >= *n)
    }
    pub fn join(&mut self, other: &Self) {
        for (device, n) in &other.0 {
            self.0.insert(device.clone(), self.at(device).max(*n));
        }
    }
    fn writer(device: &str, incarnation: &str) -> String {
        URL_SAFE_NO_PAD.encode(blake3::hash(format!("{device}.{incarnation}").as_bytes()).as_bytes())
    }
    /// A restored tree has its own lineage even if its question is
    /// cancelled. Record that fact without advancing this device's counter.
    pub fn restored(&mut self, device: &str, incarnation: &str) {
        self.0.insert(Self::writer(device, incarnation), 1);
    }
    /// A device may Get an older copy after deleting its own. Its new
    /// counter must not imply it has seen its previous incarnation's work.
    /// A second component per incarnation records that causal dependency.
    pub fn issue(&mut self, device: String, highest: &mut u64, incarnation: &str) -> Result<()> {
        let marker = Self::writer(&device, incarnation);
        self.0.insert(device.clone(), self.at(&device).max(*highest));
        self.edit(device.clone())?;
        *highest = self.at(&device);
        self.0.insert(marker, *highest);
        Ok(())
    }
    pub fn edit(&mut self, id: String) -> Result<()> {
        let next = self.at(&id).checked_add(1).filter(|n| *n < u64::MAX).ok_or(Reason::TooLarge)?;
        self.0.insert(id, next);
        Ok(())
    }
}

impl Pair {
    pub fn cancel_choice(&mut self) {
        self.take = None;
        self.take_revision = None;
        self.resolve = None;
        self.resolving_base = None;
        self.restored = false;
    }

    pub fn previous(&self) -> Option<&journal::Backup> {
        self.backups.iter().rev().find(|v| !v.brought).or_else(|| self.backups.last())
    }
}

impl Book {
    /// Trust starts with a local Get or a Get served here. Only those
    /// already in the group can introduce the next member. A stranger's
    /// claim about its own membership is never sufficient.
    pub fn allows(&self, k: &Key) -> bool {
        let mut known = HashSet::new();
        let mut todo: Vec<_> = self.parent.get(&k.id).into_iter().chain(self.issued.get(&k.id).into_iter().flatten()).collect();
        while let Some(d) = todo.pop() {
            if d == &k.device {
                return true;
            }
            if !known.insert(d) {
                continue;
            }
            if let Some(c) = self.remote.get(d).and_then(|list| list.iter().find(|c| c.id == k.id)) {
                todo.extend(&c.holders);
            }
        }
        false
    }

    pub fn held(&self, c: &Card) -> Option<&Folder> {
        let sibling = self.siblings.get(&sibling(&c.id, c.revision));
        self.local.iter().find_map(|(id, f)| {
            ((id == &c.id || Some(&f.path) == sibling)
                && f.registered
                && f.card.error.is_none()
                && f.card.revision == c.revision
                && !self.recovering(id)
                && !self.rescued.contains(id)
                && owned::is_same(&f.path, f.identity))
            .then_some(f)
        })
    }

    pub fn matches(&self, c: &Card) -> Vec<PathBuf> {
        if self.local.contains_key(&c.id) || c.error.is_some() {
            return Vec::new();
        }
        self.local
            .iter()
            .filter(|(id, f)| {
                f.registered
                    && f.card.error.is_none()
                    && f.card.revision == c.revision
                    && !self.parent.contains_key(*id)
                    && !self.recovering(id)
                    && !self.rescued.contains(*id)
                    && !self.issued.contains_key(*id)
            })
            .map(|(_, f)| f.path.clone())
            .collect()
    }
}

// Forget destroys the device key. Retain only enough authenticated local
// information to expire its private directories after observed running time.
#[cfg(not(test))]
const RETIRED: &[u8] = b"Orbiters retired project sets v1";

#[cfg(not(test))]
pub fn retire(root: &Path, key: Id) -> Result<()> {
    if !root.join("book").try_exists()? {
        return Ok(());
    }
    if root.ancestors().any(fsx::is_link) {
        return Err(Reason::Link);
    }
    let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(root.join("worker.lock"))?;
    lock.lock()?;
    let b = Store::at(root.into(), key).load()?;
    let sets: Vec<_> = b.pairs.into_values().flat_map(|p| p.backups).filter(|v| !v.decision).map(|v| (v.path, v.uuid, v.identity, 0u64)).collect();
    if !sets.is_empty() {
        orbiters_core::sealed::write(&root.join("retired"), &sets, RETIRED).map_err(|_| Reason::Disk)?;
    }
    Ok(())
}

#[cfg(not(test))]
pub fn age_retired(root: &Path, by: Duration) -> Result<()> {
    let file = root.join("retired");
    if !file.try_exists()? {
        return Ok(());
    }
    if file.ancestors().any(fsx::is_link) {
        return Err(Reason::Link);
    }
    let mut sets: Vec<(PathBuf, Option<String>, owned::FileId, u64)> =
        orbiters_core::sealed::read_authenticated(&file, RETIRED).map_err(|_| Reason::Recovery)?;
    sets.retain_mut(|(path, uuid, id, age)| {
        *age = age.saturating_add(by.as_secs());
        *age < 7 * 86400 || journal::mounted(path, uuid, *id).and_then(|id| journal::discard(path, id)).is_err()
    });
    if sets.is_empty() {
        fs::remove_file(file)?;
    } else {
        orbiters_core::sealed::write(&file, &sets, RETIRED).map_err(|_| Reason::Disk)?;
    }
    Ok(())
}
