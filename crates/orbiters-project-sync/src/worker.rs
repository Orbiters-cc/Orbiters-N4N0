use super::*;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default, Clone)]
pub struct Exchange(Arc<Mutex<Option<Arc<Service>>>>);
pub(crate) struct Service {
    pub bg: Weak<Background>,
    pub host: Host,
    pub store: Store,
    pub published: Mutex<Book>,
    pub ready: AtomicBool,
    loaded: AtomicBool,
    #[cfg(test)]
    pub served: std::sync::atomic::AtomicU64,
    #[cfg(test)]
    pub staged: std::sync::atomic::AtomicU64,
    receiving: Mutex<HashSet<String>>,
    bringing: Mutex<HashSet<String>>,
    pub receipts: Mutex<()>,
    pub received: Mutex<HashSet<String>>,
    pub serving: Mutex<BTreeMap<String, (Id, usize)>>,
    watches: Mutex<watch::Watches>,
    revisions: Mutex<BTreeMap<String, Id>>,
    observed: Mutex<Instant>,
    until: Mutex<Instant>,
    roster: Mutex<Vec<DeviceId>>,
    view: Mutex<Snapshot>,
    commands: Mutex<VecDeque<(Command, Option<Id>)>>,
    stop: AtomicBool,
    worker: Mutex<Option<std::thread::Thread>>,
    pub pictures: pictures::Pictures,
}
impl Exchange {
    pub(crate) fn service(&self) -> Option<Arc<Service>> {
        self.0.locked().clone()
    }
    pub fn stop(&self) {
        if let Some(s) = self.0.locked().take() {
            s.stop.store(true, Ordering::Release);
            s.wake()
        }
    }
    pub fn snapshot(&self) -> Option<Snapshot> {
        self.service().map(|s| s.view.locked().clone())
    }
    /// For unattended package plans only. A hand-picked change always uses
    /// the package lock directly.
    pub fn may_update_packages(&self, path: &Path) -> bool {
        let Some(s) = self.service() else { return true };
        if !s.ready.load(Ordering::Acquire) && !s.loaded.load(Ordering::Acquire) {
            return s.roster.locked().is_empty();
        }
        let Some(bg) = s.bg.upgrade() else { return false };
        let me = peer(bg.id());
        let b = s.published.locked();
        let Some((id, f)) = b.local.iter().find(|(_, f)| f.path == path && f.registered) else { return true };
        if s.receiving.locked().contains(id) || b.recovering(id) || b.rescued.contains(id) || f.card.error.is_some() {
            return false;
        }
        let peers = s.roster.locked().clone();
        for other in peers {
            let device = peer(other);
            let k = Key { id: id.clone(), device: device.clone() };
            if !b.allows(&k) {
                continue;
            }
            if b.pairs.get(&k.tag()).is_some_and(|p| p.conflict.is_some() || p.restore.is_some() || p.restored || p.confirm.is_some() || p.take.is_some()) {
                return false;
            }
            if let Some(c) = b.remote.get(&device).and_then(|cs| cs.iter().find(|c| &c.id == id && c.error != Some(Reason::Missing))) {
                if c.keeps && (!f.card.keeps || device < me) || !f.card.version.includes(&c.version) || c.restored {
                    return false;
                }
            }
        }
        true
    }
    pub fn command(&self, cmd: Command) {
        if let Some(s) = self.service() {
            if let Command::BringBack(k) = &cmd {
                if !s.bringing.locked().insert(k.id.clone()) {
                    return;
                }
            }
            // Bind an answer queued during a sibling refresh to the
            // question still visible when it was pressed.
            let shown = match &cmd {
                Command::UseLocal(k) | Command::UseRemote(k) | Command::TakeCurrent(k) | Command::PublishRestored(k) => {
                    s.view.locked().projects.iter().find(|p| &p.key == k).and_then(|p| p.question_revision)
                }
                _ => None,
            };
            s.commands.locked().push_back((cmd, shown));
            s.wake();
        }
    }
    pub fn turn(&self, bg: &Arc<Background>, peers: Vec<DeviceId>, verified_until: Option<Instant>, host: impl FnOnce() -> Host) {
        if let Some(s) = self.service() {
            if let Some(t) = verified_until {
                *s.until.locked() = t
            }
            *s.roster.locked() = peers;
            return;
        }
        let host = host();
        let data = self.attach(bg, peers, verified_until, host);
        let ex = self.clone();
        let result = std::thread::Builder::new().name("device-projects".into()).spawn(move || {
            discovery::low_priority();
            *data.worker.locked() = Some(std::thread::current());
            if let Err(e) = data.run(&ex) {
                data.view.locked().error = Some(e);
                (data.host.wake)();
                orbiters_core::log_warn!("devices: project worker stopped ({cause})", cause = e);
                // i18n: not shown (diagnostic)
            }
        });
        if result.is_err() {
            self.stop()
        }
    }
    pub(crate) fn attach(&self, bg: &Arc<Background>, peers: Vec<DeviceId>, verified_until: Option<Instant>, host: Host) -> Arc<Service> {
        let data = Arc::new(Service {
            store: Store::new(&host),
            bg: Arc::downgrade(bg),
            host,
            receiving: Mutex::default(),
            bringing: Mutex::default(),
            receipts: Mutex::default(),
            received: Mutex::default(),
            serving: Mutex::default(),
            watches: Mutex::default(),
            revisions: Mutex::default(),
            observed: Mutex::new(Instant::now()),
            until: Mutex::new(verified_until.unwrap_or_else(Instant::now)),
            roster: Mutex::new(peers),
            view: Mutex::default(),
            published: Mutex::default(),
            ready: AtomicBool::new(false),
            loaded: AtomicBool::new(false),
            #[cfg(test)]
            served: Default::default(),
            #[cfg(test)]
            staged: Default::default(),
            commands: Mutex::default(),
            stop: AtomicBool::new(false),
            worker: Mutex::default(),
            pictures: Default::default(),
        });
        *self.0.locked() = Some(data.clone());
        data
    }
    pub(crate) fn valid(&self, device: Option<DeviceId>) -> bool {
        self.service().is_some_and(|s| s.active() && device.is_none_or(|d| s.roster.locked().contains(&d) && s.direct(d)))
    }
}
impl Service {
    pub(crate) fn active(&self) -> bool {
        self.shares() && !(self.host.playing)()
    }
    /// As [`Service::active`], beside a game too.
    pub(crate) fn shares(&self) -> bool {
        !self.stop.load(Ordering::Acquire) && Instant::now() < *self.until.locked() && (self.host.current)()
    }
    pub(crate) fn shares_with(&self, d: DeviceId) -> bool {
        self.shares() && self.roster.locked().contains(&d) && self.direct(d)
    }
    pub(crate) fn roster(&self) -> Vec<DeviceId> {
        self.roster.locked().clone()
    }
    /// The small pictures of the other computers' projects, as they are shown.
    pub(crate) fn covers(&self) -> Vec<(Key, String)> {
        self.view.locked().projects.iter().filter(|p| !p.cover_jpeg.is_empty()).map(|p| (p.key.clone(), p.cover_jpeg.clone())).collect()
    }
    pub(crate) fn head(&self, device: &str) -> Result<Id> {
        Ok(*blake3::hash(&postcard::to_stdvec(&self.published.locked().cards(device))?).as_bytes())
    }
    fn direct(&self, d: DeviceId) -> bool {
        self.bg.upgrade().is_some_and(|bg| matches!(bg.status().borrow().peers.get(&d), Some(PeerPath::Direct { .. })))
    }
    fn wake(&self) {
        if let Some(worker) = self.worker.locked().as_ref() {
            worker.unpark()
        }
    }
    pub fn cancelled(&self, key: &Key) -> bool {
        self.stop.load(Ordering::Acquire) || self.commands.locked().iter().any(|(c, _)| matches!(c,Command::Stop(k)|Command::Follow(k,false) if k==key))
    }
    pub fn progress(&self, key: &Key, state: State) {
        if let Some(p) = self.view.locked().projects.iter_mut().find(|p| p.key == *key) {
            if matches!(state, State::BringingBack { .. }) {
                p.can_bring_back = false;
            }
            p.state = state
        }
        (self.host.wake)()
    }
    fn show(&self, b: &Book, error: Option<Reason>) {
        let peers = self.roster.locked().clone();
        let mut v = Snapshot { error, gallery_generation: b.generation, ..Default::default() };
        for (id, f) in &b.local {
            if f.registered {
                v.local.insert(id.clone(), f.path.clone());
            }
            let holders = v.holders.entry(id.clone()).or_default();
            if f.registered {
                if let Some(bg) = self.bg.upgrade() {
                    holders.push(peer(bg.id()));
                }
            }
            for d in &peers {
                let device = peer(*d);
                let key = Key { id: id.clone(), device: device.clone() };
                if b.allows(&key) && !b.remote.get(&device).is_some_and(|list| list.iter().any(|c| &c.id == id && c.error == Some(Reason::Missing))) {
                    holders.push(device);
                }
            }
        }
        let me = self.bg.upgrade().map(|bg| peer(bg.id())).unwrap_or_default();
        let available = if error == Some(Reason::Paused) { None } else { (self.host.room)(&self.host.destination) };
        let unit = available.as_ref().map(|r| r.unit);
        for (id, f) in &b.local {
            if let Some(winner) = v.holders[id]
                .iter()
                .filter(|d| if **d == me { f.card.keeps } else { b.remote.get(*d).is_some_and(|cards| cards.iter().any(|c| &c.id == id && c.keeps)) })
                .min()
            {
                v.keepers.insert(id.clone(), winner.clone());
            }
        }
        for d in peers {
            let device = peer(d);
            let online = self.direct(d) && self.active();
            for c in b.remote.get(&device).into_iter().flatten() {
                let key = Key { device: device.clone(), id: c.id.clone() };
                let holders = v.holders.entry(c.id.clone()).or_default();
                if !b.local.contains_key(&c.id) && c.error != Some(Reason::Missing) && !holders.contains(&device) {
                    holders.push(device.clone());
                }
                let p = b.pairs.get(&key.tag()).cloned().unwrap_or_default();
                let recovering = b.pending.contains_key(&c.id);
                if c.keeps && !b.local.contains_key(&c.id) && c.error != Some(Reason::Missing) {
                    let keeper = v.keepers.entry(c.id.clone()).or_insert_with(|| device.clone());
                    if device < *keeper {
                        keeper.clone_from(&device);
                    }
                }
                let restore_on =
                    if c.restored { Some(device.clone()) } else { b.pairs.iter().find(|(t, p)| t.ends_with(&c.id) && p.restored).map(|_| me.clone()) };
                let package_wait = c.stopped && c.error == Some(Reason::PackageConflict);
                let state = if recovering {
                    State::Error(Reason::Recovery)
                } else if p.restored {
                    State::RestoreChoice
                } else if restore_on.is_some() {
                    State::Waiting
                } else if b.rescued.contains(&c.id) || p.stopped && p.issue.is_none() && !package_wait {
                    State::Stopped
                } else if let Some(e) = p.issue.or(c.error) {
                    State::Error(e)
                } else if p.confirm.is_some() && !p.stopped {
                    p.confirm.clone().unwrap()
                } else if p.conflict.is_some() {
                    State::Conflict
                } else if p.stopped || c.stopped {
                    State::Stopped
                } else if p.requested || p.take.is_some() {
                    State::Waiting
                } else if p.common.is_some() {
                    State::Following
                } else {
                    State::Available
                };
                v.projects.push(Project {
                    key,
                    name: c.name.clone(),
                    unity: c.unity.clone(),
                    kind: c.kind,
                    hidden: c.hidden,
                    modified: c.modified,
                    bytes: c.bytes,
                    cover_jpeg: c.cover.clone(),
                    online,
                    excluded: c.excluded,
                    following: matches!(state, State::Following),
                    state,
                    destination: v.local.get(&c.id).cloned(),
                    matching: b.matches(c),
                    paused_by: [(p.stopped || b.rescued.contains(&c.id)).then(|| me.clone()), (c.stopped && !package_wait).then(|| device.clone())]
                        .into_iter()
                        .flatten()
                        .collect(),
                    requested: p.requested,
                    waiting_for: restore_on.clone().or_else(|| (package_wait || p.take.is_some()).then(|| device.clone())),
                    restore_on,
                    choice_ended: b.choice_ended.get(&c.id).cloned(),
                    question_revision: p.shown_revision,
                    error_device: if recovering {
                        Some(me.clone())
                    } else if c.error.is_some() && (p.issue.is_none() || p.issue == c.error) {
                        Some(device.clone())
                    } else {
                        p.issue.map(|_| me.clone())
                    },
                    files: c.files,
                    free_bytes: p.free.or_else(|| available.as_ref().map(|r| r.free)),
                    required_bytes: p
                        .required
                        .or_else(|| unit.and_then(|u| c.allocation.get(u.div_ceil(512).next_power_of_two().trailing_zeros().min(12) as usize).copied())),
                    conflict: p.conflict,
                    conflict_reason: p.package_conflict.as_ref().map(|_| Reason::PackageConflict),
                    can_bring_back: !p.backups.is_empty() && !self.bringing.locked().contains(&c.id),
                    recovered: p.recovered,
                    retained_files_only: p.retained_files_only,
                    recovery_error: p.recovery_error,
                    item: p.package_conflict.or(p.item).or_else(|| c.item.clone()).or_else(|| b.local.get(&c.id).and_then(|f| f.card.item.clone())),
                });
            }
        }
        let mut current = self.view.locked();
        if *current != v {
            *current = v;
            drop(current);
            (self.host.wake)()
        }
    }
    pub(crate) fn collect(&self, b: &mut Book) -> Result<()> {
        let list = (self.host.list)();
        self.picture_sources(&list);
        let quiet = if self.worker.locked().is_some() { self.watches.locked().quiet(list.iter().map(|v| v.path.clone()).collect()) } else { HashSet::new() };
        let mut found = HashSet::new();
        let mut remaining_cover = 512 * 1024;
        for local in list {
            if !self.active() {
                return Err(Reason::Paused);
            }
            let path = local.path;
            if !path.is_absolute() || path.ancestors().any(|p| p.file_name().is_some_and(|s| s.to_string_lossy().starts_with(".orbiters-"))) {
                continue;
            }
            let Ok(identity) = owned::id_of(&path) else { continue };
            // Settings may have moved before a crash. A quarantined tree
            // remains the same directory even when its product GUID changed.
            if let Some((id, _)) = b.local.iter().find(|(id, f)| {
                (b.recovering(id) || b.rescued.contains(*id))
                    && f.identity.index == identity.index
                    && f.identity.born == identity.born
                    && (f.identity == identity || f.anchor.as_ref().is_some_and(|a| scan::volume(&path).as_ref() == Some(&a.volume)))
            }) {
                let id = id.clone();
                found.insert(id.clone());
                let f = b.local.get_mut(&id).unwrap();
                if b.rescued.contains(&id) {
                    f.anchor = scan::anchor(&path);
                    f.identity = identity;
                }
                f.path = path;
                f.registered = true;
                continue;
            }
            let anchor = scan::anchor(&path);
            let id = b
                .local
                .iter()
                .find(|(_, l)| {
                    l.identity.index == identity.index
                        && l.identity.born == identity.born
                        && match (&l.anchor, &anchor) {
                            (Some(a), Some(b)) => a == b,
                            _ => l.identity == identity && l.path == path,
                        }
                })
                .map(|(k, _)| k.clone())
                .unwrap_or_else(fresh);
            if !found.insert(id.clone()) {
                continue;
            }
            if b.recovering(&id) || b.rescued.contains(&id) {
                if let Some(f) = b.local.get_mut(&id) {
                    f.path = path;
                }
                continue;
            }
            let meta = discovery::describe(path.clone(), true, &mut Default::default());
            let mut card = Card {
                id: id.clone(),
                name: meta.name,
                unity: meta.unity,
                kind: meta.kind,
                hidden: local.hidden,
                cover: local.cover_jpeg,
                modified: meta.modified,
                revision: [0; 32],
                count: 0,
                bytes: None,
                error: None,
                item: None,
                common: None,
                stopped: false,
                version: Default::default(),
                restored: false,
                keeps: false,
                allocation: vec![],
                files: 0,
                holders: vec![],
                excluded: Default::default(),
            };
            if card.cover.len() > remaining_cover {
                card.cover.clear()
            } else {
                remaining_cover -= card.cover.len()
            }
            if card.unity.len() > 80 {
                card.unity.clear()
            }
            let folder = b.local.entry(id.clone()).or_insert_with(|| Folder {
                anchor: None,
                identity,
                path: path.clone(),
                card: card.clone(),
                cache: String::new(),
                count: 0,
                outside: false,
                incarnation: fresh(),
                registered: true,
            });
            let unchanged = folder.registered
                && folder.path == path
                && quiet.contains(&path)
                && !folder.outside
                && folder.card.error.is_none()
                && folder.count > 0
                && !folder.card.version.0.is_empty();
            card.keeps = (self.host.keeps)(&path, !card.hidden);
            card.files = folder.card.files;
            card.allocation = folder.card.allocation.clone();
            card.version = folder.card.version.clone();
            card.excluded = folder.card.excluded;
            card.revision = folder.card.revision;
            folder.identity = identity;
            if anchor.is_some() {
                folder.anchor = anchor;
            }
            folder.registered = true;
            folder.path = path.clone();

            if b.pairs.values().any(|p| p.restore.as_ref() == Some(&path)) {
                card.error = Some(Reason::Restore);
                folder.card = card;
                continue;
            }
            if unchanged && scan::closed(&path).is_ok() {
                card.count = folder.card.count;
                card.revision = folder.card.revision;
                card.bytes = folder.card.bytes;
                card.modified = folder.card.modified;
                folder.card = card;
                continue;
            }
            let large = folder.count > 175_000;
            let cache = if large { Vec::new() } else { self.store.sources(folder).unwrap_or_default() };
            // The common case on a polling volume is an unchanged tree. A
            // single complete metadata walk confirms the previous stable scan.
            if !cache.is_empty()
                && !folder.card.version.0.is_empty()
                && folder.card.error.is_none()
                && scan::closed(&path).is_ok()
                && scan::package_lock(&path).is_ok_and(|_guard| scan::verify_named(&path, &cache, &|| !self.active(), &mut card.excluded).is_ok())
                && scan::closed(&path).is_ok()
            {
                card.count = folder.card.count;
                card.revision = folder.card.revision;
                card.bytes = folder.card.bytes;
                card.modified = folder.card.modified;
                folder.card = card;
                continue;
            }
            let result = if large {
                scan::paged(&path, &self.store, folder, &|| !self.active(), &mut card.item, &mut card.excluded)
            } else {
                scan::read_named(&path, Some(&cache), &|| !self.active(), &mut card.item, &mut card.excluded)
            };
            match result {
                Ok(set) => {
                    if set != cache || folder.card.error.is_some() || folder.card.version.0.is_empty() {
                        let mut next = folder.clone();
                        next.card = card;
                        if let Err(e) = self.store.publish(&set, &mut next) {
                            folder.card.error = Some(e);
                            continue;
                        }
                        // A rollback may have saved an editor's new file beside
                        // the old one. Carry only these additions through retry.
                        let mut saved_only = false;
                        if let Some((_, pair)) = b.pairs.iter_mut().find(|(t, p)| t.ends_with(&id) && p.saved_pending) {
                            pair.saved_pending = false;
                            let fresh: Vec<_> = set.iter().filter(|s| cache.binary_search_by(|v| v.entry.file.rel.cmp(&s.entry.file.rel)).is_err()).collect();
                            if !fresh.is_empty()
                                && fresh.iter().all(|s| !s.entry.dir && s.entry.file.rel.contains(" (saved "))
                                && cache
                                    .iter()
                                    .all(|s| set.binary_search_by(|v| v.entry.file.rel.cmp(&s.entry.file.rel)).is_ok_and(|i| set[i].entry == s.entry))
                            {
                                pair.saved = fresh.iter().map(|s| s.entry.file.rel.clone()).collect();
                                saved_only = true;
                            }
                        }
                        if !saved_only
                            && (next.card.revision != folder.card.revision || next.card.version.0.is_empty())
                            && !b.pairs.iter().any(|(tag, p)| tag.ends_with(&id) && p.restored)
                        {
                            next.card.version.issue(
                                peer(self.bg.upgrade().ok_or(Reason::Offline)?.id()),
                                b.highest.entry(id.clone()).or_default(),
                                &folder.incarnation,
                            )?;
                        }
                        *folder = next;
                    } else {
                        card.count = folder.card.count;
                        card.revision = folder.card.revision;
                        card.bytes = folder.card.bytes;
                        card.modified = folder.card.modified;
                        folder.card = card;
                    }
                }
                Err(Reason::Paused) => {
                    *self.watches.locked() = Default::default();
                    return Err(Reason::Paused);
                }
                Err(e) => {
                    card.error = Some(e);
                    card.cover.clear();
                    folder.card = card;
                }
            }
        }
        // An edited or separately shared sibling becomes independent.
        // Never allow a later undo to make it refreshable again.
        b.open_copies.retain(|project, copies| {
            copies.retain(|id, rev| {
                found.contains(id) && b.local.get(id).is_some_and(|f| f.card.revision == *rev) && !b.parent.contains_key(id) && !b.issued.contains_key(id)
            });
            !copies.is_empty() && b.pairs.iter().any(|(t, p)| t.ends_with(project) && p.conflict.is_some())
        });
        for (id, folder) in &mut b.local {
            if !found.contains(id) && !b.pending.contains_key(id) {
                folder.registered = false;
                for (tag, p) in &mut b.pairs {
                    if tag.ends_with(id) && p.common.is_some() {
                        p.issue = Some(Reason::Missing);
                        p.stopped = true
                    }
                }
            }
        }
        Ok(())
    }

    fn holds(&self, b: &Book, c: &Card) -> bool {
        // An answer may be pressed between a local save and the next scan.
        // Never join an extra history on the strength of a stale folder card.
        let Some(f) = b.held(c) else { return false };
        let Ok(_lock) = scan::package_lock(&f.path) else { return false };
        scan::closed(&f.path).is_ok()
            && self.store.sources(f).is_ok_and(|cache| scan::verify(&f.path, &cache, &|| !self.active()).is_ok())
            && scan::closed(&f.path).is_ok()
    }

    fn commands(&self, ex: &Exchange, b: &mut Book) -> Result<()> {
        let queue = std::mem::take(&mut *self.commands.locked());
        for (cmd, question) in queue {
            let k = match &cmd {
                Command::Get(k)
                | Command::Stop(k)
                | Command::Follow(k, _)
                | Command::UseLocal(k)
                | Command::UseRemote(k)
                | Command::KeepBoth(k)
                | Command::Reconnect(k, _)
                | Command::Rescue(k)
                | Command::BringBack(k)
                | Command::Dismiss(k)
                | Command::TakeCurrent(k)
                | Command::Approve(k, _)
                | Command::PublishRestored(k) => k,
            };
            if !b.remote.get(&k.device).is_some_and(|v| v.iter().any(|c| c.id == k.id)) {
                if matches!(cmd, Command::BringBack(_)) {
                    self.bringing.locked().remove(&k.id);
                }
                continue;
            }
            let p = b.pairs.entry(k.tag()).or_default();
            match cmd {
                Command::Dismiss(_) => {
                    p.recovery_error = None;
                    p.recovered = None;
                    p.retained_files_only = false;
                    b.choice_ended.remove(&k.id);
                }
                Command::Reconnect(_, ref path) => {
                    p.reconnect = Some(path.clone());
                    p.stopped = false;
                    p.requested = true;
                }
                Command::Get(_) | Command::Follow(_, true) => {
                    if matches!(cmd, Command::Follow(_, true)) {
                        b.rescued.remove(&k.id);
                    }
                    p.reconnect = None;
                    if matches!(cmd, Command::Get(_))
                        && !b.pending.contains_key(&k.id)
                        && b.local.get(&k.id).is_some_and(|f| !f.registered || !owned::is_same(&f.path, f.identity))
                    {
                        b.local.remove(&k.id);
                        let backups = std::mem::take(&mut p.backups);
                        *p = Pair { backups, partial: p.partial.take(), ..Default::default() };
                    }
                    if let Some(path) = p.restore.clone() {
                        if let Err(e) = self.register(b, k, &path) {
                            b.pairs.get_mut(&k.tag()).unwrap().issue = Some(e)
                        }
                    } else if p.conflict.is_none() {
                        p.requested = true;
                        p.stopped_for_loss = false;
                        p.stopped = false;
                        p.issue = None;
                    }
                }
                Command::Approve(_, rev) => {
                    if matches!(p.confirm,Some(State::Confirm{revision,..}) if revision==rev) {
                        if let Some(f) = b.local.get(&k.id) {
                            p.approved = Some((f.card.revision, rev));
                            p.confirm = None;
                        }
                    }
                }
                Command::Stop(_) | Command::Follow(_, false) => {
                    p.cancel_choice();
                    p.reconnect = None;
                    p.approved = None;
                    p.confirm = None;
                    p.stopped_for_loss = false;
                    p.stopped = true;
                    p.requested = false;
                    p.issue = None;
                }
                Command::KeepBoth(_) => {
                    if p.conflict.take().is_some() {
                        b.open_copies.remove(&k.id);
                        p.package_conflict = None;
                        p.stopped_for_loss = false;
                        p.stopped = true;
                        p.requested = false;
                        p.issue = None;
                    }
                }
                Command::UseLocal(_) | Command::UseRemote(_) | Command::TakeCurrent(_) | Command::PublishRestored(_)
                    if (p.restored && matches!(cmd, Command::TakeCurrent(_) | Command::PublishRestored(_)))
                        || (p.conflict.is_some() && matches!(cmd, Command::UseLocal(_) | Command::UseRemote(_))) =>
                {
                    let c = b.remote[&k.device].iter().find(|c| c.id == k.id).unwrap().clone();
                    let roster = self.roster.locked().clone();
                    let to = roster.iter().copied().find(|d| peer(*d) == k.device);
                    if to.is_none() || c.stopped || p.stopped || c.error == Some(Reason::Missing) {
                        p.cancel_choice();
                        p.conflict = None;
                        p.package_conflict = None;
                        b.choice_ended.insert(k.id.clone(), k.device.clone());
                        continue;
                    }
                    if b.pending.contains_key(&k.id) || b.rescued.contains(&k.id) {
                        continue;
                    }
                    let restoring = matches!(cmd, Command::TakeCurrent(_) | Command::PublishRestored(_));
                    let remote = matches!(cmd, Command::TakeCurrent(_) | Command::UseRemote(_));
                    let shown = p.conflict_version.clone();
                    if question.is_some() && question != p.shown_revision {
                        b.choice_ended.insert(k.id.clone(), k.device.clone());
                        continue;
                    }
                    if (remote || restoring) && p.shown_revision != Some(c.revision) {
                        // A newer save was never part of the old question.
                        // Keep a restored folder protected, even when its
                        // old vector looks like an ordinary predecessor.
                        if restoring {
                            p.shown_revision = Some(c.revision);
                            b.choice_ended.insert(k.id.clone(), k.device.clone());
                            continue;
                        }
                        p.cancel_choice();
                        p.conflict = None;
                        p.package_conflict = None;
                        b.choice_ended.insert(k.id.clone(), k.device.clone());
                        continue;
                    }
                    let promote = if matches!(cmd, Command::UseRemote(_)) && p.package_conflict.is_some() {
                        // Explicitly follow the already embedded sibling here.
                        // Leave the original project and its checkout independent.
                        let Some(id) = b
                            .local
                            .iter()
                            .find(|(_, f)| Some(&f.path) == p.conflict.as_ref() && f.registered && f.card.revision == c.revision && f.card.error.is_none())
                            .map(|(id, _)| id.clone())
                        else {
                            p.issue = Some(Reason::Changed);
                            continue;
                        };
                        Some(id)
                    } else {
                        None
                    };
                    // Publishing a backup is itself a destructive choice for
                    // the peer. Keep the chosen current revision here first.
                    if matches!(cmd, Command::PublishRestored(_)) && !self.holds(b, &c) {
                        if let Err(e) = self.receive(ex, b, to.unwrap(), &c, true) {
                            b.pairs.get_mut(&k.tag()).unwrap().issue = Some(e);
                            continue;
                        }
                    }
                    let Some(local) = b.local.get_mut(&k.id) else { continue };
                    let incarnation = local.incarnation.clone();
                    let mut version = local.card.version.clone();
                    if restoring {
                        // TakeCurrent is only committed by the verified install.
                        version.join(&c.version);
                    } else if let Some(shown) = shown {
                        version.join(&shown);
                    } else {
                        continue;
                    }
                    for device in roster.into_iter().map(peer).filter(|device| device != &k.device) {
                        if b.allows(&Key { id: k.id.clone(), device: device.clone() }) {
                            if let Some(other) = b.remote.get(&device).and_then(|cards| cards.iter().find(|other| other.id == k.id)) {
                                if self.holds(b, other) {
                                    version.join(&other.version);
                                }
                            }
                        }
                    }
                    let me = peer(self.bg.upgrade().ok_or(Reason::Offline)?.id());
                    let high = b.highest.entry(k.id.clone()).or_default();
                    *high = (*high).max(c.version.at(&me));
                    if let Err(e) = version.issue(me.clone(), high, &incarnation) {
                        b.pairs.get_mut(&k.tag()).unwrap().issue = Some(e);
                        continue;
                    }
                    version.mark_decision(&me);
                    b.choice_ended.remove(&k.id);
                    b.open_copies.remove(&k.id);
                    for (tag, p) in &mut b.pairs {
                        if tag.ends_with(&k.id) {
                            p.cancel_choice();
                            p.conflict = None;
                            p.package_conflict = None;
                            p.issue = None;
                        }
                    }
                    if let Some(id) = promote {
                        let mut embedded = b.local.remove(&id).unwrap();
                        let mut original = b.local.remove(&k.id).unwrap();
                        original.card.id = fresh();
                        original.card.version = Default::default();
                        original.card.version.issue(
                            peer(self.bg.upgrade().ok_or(Reason::Offline)?.id()),
                            b.highest.entry(original.card.id.clone()).or_default(),
                            &original.incarnation,
                        )?;
                        b.local.insert(original.card.id.clone(), original);
                        embedded.card.id = k.id.clone();
                        embedded.card.version = version;
                        embedded.incarnation = fresh();
                        b.siblings.remove(&sibling(&k.id, c.revision));
                        b.local.insert(k.id.clone(), embedded);
                        b.generation = b.generation.wrapping_add(1);
                    } else if remote {
                        let p = b.pairs.get_mut(&k.tag()).unwrap();
                        p.resolving_base = Some(b.local[&k.id].card.revision);
                        p.take = Some(c.version.clone());
                        p.take_revision = Some(c.revision);
                        p.resolve = Some(version);
                    } else {
                        b.local.get_mut(&k.id).unwrap().card.version = version;
                    }
                }
                Command::UseRemote(_) | Command::UseLocal(_) | Command::TakeCurrent(_) | Command::PublishRestored(_) => (),
                Command::Rescue(_) => {
                    if let Some(job) = b.pending.get(&k.id).cloned() {
                        match job.rescue() {
                            Ok(path) => {
                                b.pending.remove(&k.id);
                                b.rescued.insert(k.id.clone());
                                b.open_copies.remove(&k.id);
                                if let Some(id) = &job.refresh {
                                    b.rescued.insert(id.clone());
                                }
                                for id in std::iter::once(&k.id).chain(job.refresh.iter()) {
                                    if let Some(f) = b.local.get_mut(id) {
                                        f.card.error = Some(Reason::Changed);
                                        f.card.bytes = None;
                                    }
                                }
                                p.partial = None;
                                p.recovered = Some(path);
                                p.retained_files_only = true;
                                p.recovery_error = None;
                                p.issue = None;
                                for (tag, other) in &mut b.pairs {
                                    if tag.ends_with(&k.id) {
                                        other.stopped = true;
                                        other.issue = None;
                                        other.cancel_choice();
                                        other.requested = false;
                                        other.confirm = None;
                                        other.conflict = None;
                                        other.package_conflict = None;
                                        if job.key.tag() == *tag {
                                            other.partial = None;
                                        }
                                    }
                                }
                            }
                            Err(e) => p.recovery_error = Some(e),
                        }
                    }
                }
                Command::BringBack(_) => {
                    let result = if b.pending.contains_key(&k.id) { Err(Reason::Recovery) } else { self.bring_back(b, k) };
                    self.bringing.locked().remove(&k.id);
                    if let Err(e) = result {
                        b.pairs.entry(k.tag()).or_default().recovery_error = Some(e);
                    }
                }
            }
        }
        self.store.save(b)
    }
    fn sync_card(&self, ex: &Exchange, b: &mut Book, to: DeviceId, c: &Card) -> Result<()> {
        let k = Key { device: peer(to), id: c.id.clone() };
        let tag = k.tag();
        if b.recovering(&c.id) {
            return Err(Reason::Recovery);
        }
        if b.rescued.contains(&c.id) {
            return Ok(());
        }
        if let Some(p) = b.pairs.get_mut(&tag) {
            if (c.stopped || p.stopped || c.error == Some(Reason::Missing)) && (p.restored || p.take.is_some()) {
                p.cancel_choice();
                b.choice_ended.insert(c.id.clone(), k.device.clone());
            }
            if (c.stopped || p.stopped) && p.issue == Some(Reason::Recovery) {
                p.issue = None;
            }
        }
        let blocked = b.pairs.iter().any(|(t, p)| t.ends_with(&c.id) && t != &tag && p.restored);
        if blocked || c.restored {
            return Ok(());
        }
        let local = b.local.get(&c.id);
        if local.is_some() && !b.allows(&k) {
            return Ok(());
        }
        let pair = b.pairs.entry(tag).or_default();
        if let Some(State::Confirm { revision, .. }) = pair.confirm {
            if revision == c.revision && local.is_some_and(|f| Some(f.card.revision) == pair.common) {
                return Ok(());
            }
            pair.confirm = None;
            pair.approved = None;
        }
        if pair.stopped || pair.restore.is_some() || (c.stopped && !pair.requested) {
            return Ok(());
        }
        if let Some(e) = c.error {
            return Err(e);
        }
        pair.issue = None;
        pair.item = None;
        if let Some(f) = local {
            if !f.registered {
                pair.stopped = true;
                return Err(Reason::Missing);
            }
            if let Some(e) = f.card.error {
                return Err(e);
            }
            let here = f.card.revision;
            pair.destination = Some(f.path.clone());
            let current = &f.card.version;
            let me = peer(self.bg.upgrade().ok_or(Reason::Offline)?.id());
            let take = pair.take.as_ref() == Some(&c.version) && pair.take_revision == Some(c.revision) && pair.resolving_base == Some(here);
            let high = b.highest.entry(c.id.clone()).or_default();
            *high = (*high).max(current.at(&me));
            if !take && c.version.at(&me) > *high && here != c.revision {
                // A peer has already seen a later edit *by this device*. A
                // restored application database cannot safely issue that edit again.
                *high = c.version.at(&me);
                if !pair.restored {
                    let f = b.local.get_mut(&c.id).unwrap();
                    f.incarnation = fresh();
                    f.card.version.restored(&me, &f.incarnation);
                }
                pair.restored = true;
                pair.shown_revision = Some(c.revision);
                return Ok(());
            }
            if pair.restored {
                return Ok(());
            }
            if pair.take.is_some() && !take {
                pair.cancel_choice();
                b.choice_ended.insert(c.id.clone(), k.device.clone());
            }
            if here == c.revision {
                let mut version = pair.resolve.take().unwrap_or_else(|| current.clone());
                version.join(&c.version);
                *high = (*high).max(version.at(&me));
                b.local.get_mut(&c.id).unwrap().card.version = version;
                pair.conflict = None;
                pair.package_conflict = None;
                pair.common = Some(here);
                pair.cancel_choice();
                pair.requested = false;
                return Ok(());
            }
            if !take && current != &c.version && current.includes(&c.version) {
                // A local edit may have arrived before the first receipt.
                // Reuse the known predecessor for page comparison only.
                pair.conflict = None;
                pair.package_conflict = None;
                if self.store.known(c.revision) {
                    pair.common = Some(c.revision);
                }
                return Ok(());
            }
            let conflict = !take && (current == &c.version || !c.version.includes(current));
            if conflict && pair.package_conflict.is_none() {
                if let Some(path) = b
                    .siblings
                    .get(&sibling(&k.id, c.revision))
                    .filter(|p| b.local.values().any(|f| f.registered && &f.path == *p && f.card.revision == c.revision && owned::is_same(p, f.identity)))
                {
                    pair.conflict = Some(path.clone());
                    pair.conflict_version = Some(c.version.clone());
                    pair.shown_revision = Some(c.revision);
                    return Ok(());
                }
            }
            if let Some(path) = &pair.conflict {
                if conflict || pair.package_conflict.is_some() {
                    if pair.shown_revision == Some(c.revision) {
                        pair.conflict_version = Some(c.version.clone());
                        return Ok(());
                    }
                    // A kept package checkout is never rewritten. The next
                    // answer can only refer to the revision already received.
                    if pair.package_conflict.is_some() {
                        return Ok(());
                    }
                    if !b.local.values().any(|f| {
                        f.registered
                            && &f.path == path
                            && Some(f.card.revision) == pair.shown_revision
                            && f.card.error.is_none()
                            && owned::is_same(path, f.identity)
                            && !b.issued.contains_key(&f.card.id)
                            && !b.parent.contains_key(&f.card.id)
                    }) {
                        return Ok(());
                    }
                } else {
                    pair.conflict = None;
                }
            }
            // This hash is a local verification baseline and page cache hint.
            // Neither ordering nor permission depends on a peer's receipt hash.
            if !conflict {
                pair.common = Some(here);
            }
            self.receiving.locked().insert(c.id.clone());
            let result = self.receive(ex, b, to, c, conflict);
            self.receiving.locked().remove(&c.id);
            return result;
        }
        if let Some(path) = pair.reconnect.clone() {
            if !b.matches(c).contains(&path) {
                let p = b.pairs.get_mut(&k.tag()).unwrap();
                p.requested = false;
                p.reconnect = None;
                return Ok(());
            }
            scan::persistent(&path)?;
            let id = b.local.iter().find(|(_, f)| f.path == path && f.registered).ok_or(Reason::Missing)?.0.clone();
            let folder = &b.local[&id];
            scan::closed(&path)?;
            let _guard = scan::package_lock(&path)?;
            scan::verify(&path, &self.store.sources(folder)?, &|| !self.active())?;
            // Record the same receipt as a Get. The verified local payload
            // supplies every byte, so this needs only manifest pages.
            for page in 0..(c.count as usize).div_ceil(PAGE) {
                if self.cancelled(&k) {
                    return Err(Reason::Paused);
                }
                let data = ex.call(to, wire::Ask::Get(c.id.clone(), c.revision, page as u32))?;
                let entries: Vec<Entry> = postcard::from_bytes(&data)?;
                if entries.into_iter().ne(self.store.page(folder, page)?.into_iter().map(|s| s.entry)) {
                    return Err(Reason::Changed);
                }
            }
            scan::closed(&path)?;
            ex.call(to, wire::Ask::Got(c.id.clone(), c.revision))?;
            let mut f = b.local.remove(&id).unwrap();
            f.card.id = c.id.clone();
            f.card.version = c.version.clone();
            b.local.insert(c.id.clone(), f);
            b.parent.insert(c.id.clone(), k.device.clone());
            let pair = b.pairs.get_mut(&k.tag()).unwrap();
            pair.reconnect = None;
            pair.common = Some(c.revision);
            pair.destination = Some(path);
            pair.requested = false;
            return Ok(());
        }
        if pair.requested && pair.common.is_none() {
            self.receive(ex, b, to, c, false)?
        }
        Ok(())
    }
    fn replay(&self, b: &mut Book) -> Result<()> {
        self.store.save(b)?;
        let _ = self.store.recover_pending();
        *b = self.store.load()?;
        *self.published.locked() = b.clone();
        Ok(())
    }

    pub(crate) fn round(&self, ex: &Exchange, b: &mut Book, scan: bool) -> Result<()> {
        scan::sample(self.worker.locked().is_some());
        if b.journal.is_some() || !b.pending.is_empty() {
            self.replay(b)?;
        }
        let pending: Vec<_> = b
            .pairs
            .iter()
            .filter(|(_, p)| {
                matches!(p.issue, None | Some(Reason::Paused | Reason::UnityOpen | Reason::Changed | Reason::Offline | Reason::Disk | Reason::Busy))
            })
            .filter_map(|(tag, p)| {
                let (device, id) = tag.split_once('.')?;
                Some((Key { device: device.into(), id: id.into() }, p.restore.clone()?))
            })
            .collect();
        for (k, path) in pending {
            if let Err(e) = self.register(b, &k, &path) {
                b.pairs.get_mut(&k.tag()).unwrap().issue = Some(e);
            }
        }
        let peers = self.roster.locked().clone();
        let roster: HashSet<_> = peers.iter().copied().map(peer).collect();
        for (tag, p) in &mut b.pairs {
            if let Some((device, id)) = tag.split_once('.') {
                if !roster.contains(device) && (p.take.is_some() || p.restored) {
                    p.cancel_choice();
                    b.choice_ended.insert(id.to_owned(), device.to_owned());
                }
            }
        }
        if !self.commands.locked().is_empty() {
            self.commands(ex, b)?
        }
        {
            let _guard = self.receipts.locked();
            if self.host.data.join("issued").try_exists()? {
                b.issued = self.store.read("issued")?;
            }
            // Only a new explicit Get clears a stop caused by loss. A manual
            // Stop stays in force even if the other member downloads again.
            for tag in self.received.locked().drain() {
                if let Some(p) = b.pairs.get_mut(&tag).filter(|p| p.stopped_for_loss && p.issue == Some(Reason::Missing)) {
                    p.stopped_for_loss = false;
                    p.stopped = false;
                    p.issue = None;
                }
            }
        }
        let direct: Vec<_> = peers.iter().copied().filter(|d| self.direct(*d)).collect();
        if self.observed.locked().elapsed() >= Duration::from_secs(60) {
            let last = std::mem::replace(&mut *self.observed.locked(), Instant::now());
            let observed = last.elapsed().min(Duration::from_secs(90));
            let calendar = journal::expire(b, observed);
            (self.host.age_retired)(calendar);
            self.store.save(b)?;
        }
        if (scan || !self.ready.load(Ordering::Acquire)) && !direct.is_empty() {
            self.collect(b)?;
            self.store.sweep(b);
            self.store.save(b)?;
            *self.published.locked() = b.clone();
            self.ready.store(true, Ordering::Release);
        }
        for to in direct {
            if !ex.valid(Some(to)) {
                continue;
            }
            let device = peer(to);
            let head = match ex.call(to, wire::Ask::Head) {
                Ok(bytes) => Id::try_from(bytes).map_err(|_| Reason::Invalid)?,
                Err(Reason::Update | Reason::Offline) => continue,
                Err(e) => return Err(e),
            };
            let mut cards = if !scan && self.revisions.locked().get(&device) == Some(&head) {
                b.remote.get(&device).cloned().unwrap_or_default()
            } else {
                let list = match ex.list(to) {
                    Ok(v) => v,
                    Err(Reason::Update | Reason::Offline) => continue,
                    Err(e) => return Err(e),
                };
                self.revisions.locked().insert(device.clone(), head);
                list
            };
            // Keep a missing project as a stopped row. A removal never becomes an empty revision.
            for prev in b.remote.get(&device).into_iter().flatten() {
                if !cards.iter().any(|v| v.id == prev.id) {
                    let mut gone = prev.clone();
                    gone.error = Some(Reason::Missing);
                    gone.bytes = None;
                    if let Some(p) = b.pairs.get_mut(&format!("{device}.{}", prev.id)) {
                        if p.common.is_some() {
                            if !p.stopped {
                                p.stopped_for_loss = true;
                            }
                            p.stopped = true;
                            p.issue = Some(Reason::Missing);
                        }
                    }
                    if cards.len() < 4096 {
                        cards.push(gone);
                    }
                }
            }
            b.remote.insert(device.clone(), cards.clone());
            self.show(b, None);
            for c in cards {
                if !ex.valid(Some(to)) {
                    break;
                }
                let tag = format!("{device}.{}", c.id);
                let _ = crate::refused();
                if let Err(e) = self.sync_card(ex, b, to, &c) {
                    let refused = crate::refused();
                    if let Some(job) = b.journal.take() {
                        b.pending.insert(job.key.id.clone(), job);
                    }
                    let p = b.pairs.entry(tag).or_default();
                    if p.issue != Some(e) && e.ours() {
                        orbiters_core::log_warn!("devices: project copy paused ({cause})", cause = e); // i18n: not shown (diagnostic)
                    } else if p.issue != Some(e) && e == Reason::Disk {
                        orbiters_core::log_info!("devices: project copy paused ({cause}, the system's error {refused})", cause = e, refused = refused); // i18n: not shown (diagnostic)
                    } else if p.issue != Some(e) && !matches!(e, Reason::Missing | Reason::UnityOpen | Reason::Paused | Reason::Offline) {
                        orbiters_core::log_info!("devices: project copy paused ({cause})", cause = e); // i18n: not shown (diagnostic)
                    }
                    if matches!(e, Reason::Name | Reason::Package) && p.item.is_none() {
                        p.item = c
                            .item
                            .clone()
                            .or_else(|| b.local.get(&c.id).and_then(|f| f.card.item.clone()))
                            .or_else(|| Some(if e == Reason::Name { c.name.clone() } else { "Packages/manifest.json".into() }));
                    }
                    if e == Reason::SavedBeside {
                        p.saved_pending = true;
                        p.recovery_error = Some(e);
                    }
                    p.issue = Some(e);
                }
            }
        }
        if self.ready.load(Ordering::Acquire) {
            self.store.save(b)?;
            *self.published.locked() = b.clone();
        }
        #[cfg(test)]
        self.show(b, None);
        Ok(())
    }
    fn run(&self, ex: &Exchange) -> Result<()> {
        fs::create_dir_all(&self.host.data)?;
        // A retiring account worker may be finishing a committed rename.
        let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(self.host.data.join("worker.lock"))?;
        lock.lock()?;
        let mut b = self.store.load()?;
        *self.published.locked() = b.clone();
        self.loaded.store(true, Ordering::Release);
        self.show(&b, None);
        let mut last = None;
        while !self.stop.load(Ordering::Acquire) && self.bg.strong_count() > 0 {
            if !self.commands.locked().is_empty() && !self.active() {
                let mut queue = self.commands.locked();
                queue.retain(|(c, _)| {
                    if let Command::Stop(k) | Command::Follow(k, false) = c {
                        let p = b.pairs.entry(k.tag()).or_default();
                        p.stopped_for_loss = false;
                        p.stopped = true;
                        p.requested = false;
                        false
                    } else {
                        true
                    }
                });
                drop(queue);
                self.store.save(&b)?;
            }
            if self.active() {
                let scan = last.is_none_or(|t: Instant| t.elapsed() >= Duration::from_secs(60));
                let error = self.round(ex, &mut b, scan).err();
                if scan && error.is_none() && self.ready.load(Ordering::Acquire) {
                    last = Some(Instant::now())
                }
                self.show(&b, error);
            } else {
                // A worker can already own worker.lock when deferred startup
                // recovery wakes. Local replay needs no verification lease.
                if (b.journal.is_some() || !b.pending.is_empty()) && !(self.host.playing)() {
                    scan::sample(true);
                    self.replay(&mut b)?;
                }
                self.show(&b, Some(Reason::Paused))
            }
            if self.commands.locked().is_empty() || !self.active() || b.journal.is_some() {
                std::thread::park_timeout(Duration::from_secs(12));
            }
        }
        Ok(())
    }
}
