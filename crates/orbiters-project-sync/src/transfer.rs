use super::*;
use journal::{Difference, Job};
use std::io::Write;
use wire::Ask;
use worker::{Exchange, Service};

fn place(parent: &Path, name: &str, suffix: &str) -> Result<PathBuf> {
    if !scan::name(name) || name.contains('/') || name.starts_with('.') {
        return Err(Reason::Name);
    }
    for n in 0..1000 {
        let extra = if n == 0 { String::new() } else { format!(" ({n})") };
        let label = format!("{name}{suffix}{extra}");
        if !scan::name(&label) {
            return Err(Reason::Name);
        }
        let path = parent.join(label);
        if !path.try_exists()? && templates::shared_place(&path) {
            return Ok(path);
        }
    }
    Err(Reason::Disk)
}
pub fn room(need: &size::Need, free: Option<size::Room>) -> Result<()> {
    let free = free.ok_or(Reason::SpaceUnknown)?;
    if free.free < need.room(free.unit) {
        return Err(Reason::NoSpace);
    }
    Ok(())
}
/// A peer must not be able to turn the next local scan into an export of
/// arbitrary folders via a file: URI. Only already materialized packages qualify.
#[cfg(test)]
pub(crate) fn audit(stage: &Path) -> Result<()> {
    audit_files(stage, &[], &mut None)
}
fn audit_files(stage: &Path, entries: &[Entry], item: &mut Option<String>) -> Result<()> {
    let packages = stage.join("Packages");
    if !packages.exists() {
        return Ok(());
    }
    for e in fs::read_dir(&packages)? {
        let e = e?;
        let embedded = e.file_type()?.is_dir();
        let file = if embedded { e.path().join("package.json") } else { e.path() };
        if !embedded && !["manifest.json", "packages-lock.json", "vpm-manifest.json"].iter().any(|n| e.file_name() == *n) {
            continue;
        }
        if !file.is_file() {
            continue;
        }
        if file.metadata()?.len() > 16 << 20 || fsx::is_link(&file) {
            return Err(Reason::Invalid);
        }
        *item = file.strip_prefix(stage).ok().map(|p| p.to_string_lossy().into_owned());
        let v: serde_json::Value = serde_json::from_slice(templates::without_bom(&fs::read(&file)?)).map_err(|_| Reason::Package)?;
        for section in ["dependencies", "locked", "vpmDependencies"] {
            for (name, dep) in v[section].as_object().into_iter().flatten() {
                *item = Some(name.clone());
                if !scan::name(name) || name.contains('/') {
                    return Err(Reason::Package);
                }
                let Some(value) = dep.as_str().or_else(|| dep["version"].as_str()) else { continue };
                if let Some(local) = value.strip_prefix("file:") {
                    let base = if embedded { file.parent().unwrap() } else { &packages };
                    if Path::new(local).is_absolute() || local.contains([':', '\\']) {
                        return Err(Reason::Package);
                    }
                    let mut rel = base.strip_prefix(stage).map_err(|_| Reason::Package)?.to_path_buf();
                    for c in Path::new(local).components() {
                        use std::path::Component::*;
                        match c {
                            Normal(n) => rel.push(n),
                            CurDir => (),
                            ParentDir if rel.pop() => (),
                            _ => return Err(Reason::Package),
                        }
                    }
                    let name = rel.to_string_lossy().replace('\\', "/");
                    if entries.binary_search_by(|e| e.file.rel.cmp(&name)).is_err() {
                        return Err(Reason::Package);
                    }
                }
            }
        }
    }
    *item = None;
    Ok(())
}
fn attributes(path: &Path, e: &Entry) -> Result<()> {
    let mut perm = fs::metadata(path)?.permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        perm.set_mode(if e.exec { 0o755 } else { 0o644 });
    }
    #[cfg(windows)]
    perm.set_readonly(e.readonly);
    #[cfg(unix)]
    if e.readonly {
        perm.set_readonly(true)
    }
    fs::set_permissions(path, perm)?;
    Ok(())
}

struct Prepared {
    cache: Vec<scan::Source>,
    entries: Vec<Entry>,
    diff: Difference,
}

impl Service {
    pub fn recover(&self, b: &mut Book) -> Result<()> {
        self.apply(b, None)
    }
    fn apply(&self, b: &mut Book, prepared: Option<Prepared>) -> Result<()> {
        if let Some(job) = b.journal.clone() {
            let folder = b.local.get(job.refresh.as_ref().unwrap_or(&job.key.id)).cloned();
            let common = if let Some(id) = &job.refresh {
                b.open_copies.get(&job.key.id).and_then(|copies| copies.get(id)).copied()
            } else {
                b.pairs.get(&job.key.tag()).and_then(|p| p.common)
            };
            let result = job.apply(
                |step| {
                    if step != 0 || !job.untouched() {
                        return Ok(());
                    }
                    let saved;
                    let cached = if let Some(p) = &prepared {
                        &p.cache
                    } else {
                        saved = folder.as_ref().map(|f| self.store.sources(f)).transpose()?.unwrap_or_default();
                        &saved
                    };
                    let stop = || !self.active() || self.cancelled(&job.key);
                    scan::verify(&job.dest, cached, &stop)?;

                    // The cache index and all its pages were authenticated under this
                    // device key. The sealed card records the digest of that exact set.
                    if stop() || folder.as_ref().map(|f| f.card.revision) != common || common.is_none() {
                        return Err(Reason::Changed);
                    }
                    Ok(())
                },
                || {
                    b.journal.as_mut().ok_or(Reason::Recovery)?.rollback = true;
                    self.store.save(b)
                },
            );
            if let Err(e) = result {
                // With no rename committed the original is intact. Leave staging
                // for resume or reevaluate a conflict against the next scan.
                if job.untouched() {
                    b.journal = None;
                    self.store.save(b)?;
                    if let Some(old) = &job.old {
                        let _ = journal::discard(&old.path, old.identity);
                    }
                } else if let Some(job) = b.journal.take() {
                    b.pending.insert(job.key.id.clone(), job);
                    self.store.save(b)?;
                }
                return Err(e);
            }
            job.finish(b)?;
            self.store.save(b)?;
            if job.old.is_some() {
                let _ = journal::discard(&job.stage, job.staged);
            }
            if job.files_only {
                return Ok(());
            }
            self.register_with(b, &job.key, &job.dest, prepared)?;
        }
        Ok(())
    }
    pub fn register(&self, b: &mut Book, key: &Key, path: &Path) -> Result<()> {
        self.register_with(b, key, path, None)
    }
    fn register_with(&self, b: &mut Book, key: &Key, path: &Path, prepared: Option<Prepared>) -> Result<()> {
        let pair = b.pairs.get_mut(&key.tag()).ok_or(Reason::Recovery)?;
        let folder = b.local.values_mut().find(|f| f.path == path).ok_or(Reason::Recovery)?;
        if !owned::is_same(path, folder.identity) {
            return Err(Reason::Changed);
        }
        pair.issue = Some(Reason::Registration);
        if !(self.host.register)(path) {
            return Err(Reason::Registration);
        }
        self.progress(key, State::Restoring);
        scan::closed(path)?;
        let guard = scan::package_lock(path)?;
        let prepared = prepared.filter(|_| templates::installed_dependencies_complete(path).unwrap_or(false));
        if !(self.host.restore)(path, folder.identity) {
            return Err(Reason::Restore);
        }
        // Advertise the actual post-restore state and prime the new file identities.
        scan::closed(path)?;
        let mut sources = if let Some(p) = prepared {
            scan::applied(path, p.cache, p.entries, &p.diff, &|| !self.active())?
        } else {
            drop(guard);
            let cache = self.store.sources(folder).unwrap_or_default();
            scan::read(path, Some(&cache), &|| !self.active())?
        };
        scan::closed(path)?;
        if cfg!(windows) {
            if let Ok(manifest) = self.store.manifest(folder.card.revision) {
                for s in &mut sources {
                    if let Ok(i) = manifest.binary_search_by(|e| e.file.rel.cmp(&s.entry.file.rel)) {
                        s.entry.exec = manifest[i].exec;
                    }
                }
            }
        }
        let before = folder.card.revision;
        let mut next = folder.clone();
        next.card.keeps = (self.host.keeps)(path, !next.card.hidden);
        self.store.publish(&sources, &mut next)?;
        if next.card.revision != before || next.card.version.0.is_empty() {
            next.card.version.issue(
                peer(self.bg.upgrade().ok_or(Reason::Offline)?.id()),
                b.highest.entry(next.card.id.clone()).or_default(),
                &next.incarnation,
            )?;
        }
        *folder = next;
        pair.restore = None;
        pair.issue = None;
        b.generation = b.generation.wrapping_add(1);
        self.store.save(b)
    }
    pub fn bring_back(&self, b: &mut Book, k: &Key) -> Result<()> {
        let backup = b.pairs.get(&k.tag()).and_then(Pair::previous).ok_or(Reason::Missing)?;
        self.progress(k, State::BringingBack { bytes: 0, total: 0 });
        let folder = b.local.get(&k.id).ok_or(Reason::Missing)?;
        let dest = place(backup.path.parent().ok_or(Reason::Disk)?, &folder.card.name, " (recovered)")?;
        if journal::mounted(&backup.path, &backup.uuid, backup.identity).is_err() {
            return Err(Reason::Missing);
        }
        let current = owned::is_same(&folder.path, folder.identity);
        if current {
            scan::closed(&folder.path)?;
        }
        let entries = self.store.manifest(backup.revision)?;
        let need = scan::validate(entries.iter(), Some(&dest))?;
        let parent = dest.parent().ok_or(Reason::Disk)?;
        let cache = if current { self.store.sources(folder).unwrap_or_default() } else { Vec::new() };
        let by_hash: std::collections::HashMap<_, _> = cache.iter().filter(|s| !s.entry.dir).map(|s| (s.entry.file.hash, s)).collect();
        let mut missing = HashSet::new();
        let retained = |entry: &Entry| backup.path.join(backup.portable.get(&entry.file.rel).unwrap_or(&entry.file.rel));
        for e in entries.iter().filter(|e| !e.dir) {
            if !retained(e).is_file() && !by_hash.get(&e.file.hash).is_some_and(|s| s.check().is_ok()) {
                missing.insert(e.file.hash);
            }
        }
        let mut found = std::collections::HashMap::new();
        for other in b.pairs.iter().filter(|(tag, _)| tag.ends_with(&k.id)).flat_map(|(_, p)| &p.backups) {
            if missing.is_empty() {
                break;
            }
            if other.path == backup.path || journal::mounted(&other.path, &other.uuid, other.identity).is_err() {
                continue;
            }
            let Ok(manifest) = self.store.manifest(other.revision) else { continue };
            for e in manifest {
                let f = e.file;
                if missing.contains(&f.hash) {
                    let path = other.path.join(other.portable.get(&f.rel).unwrap_or(&f.rel));
                    if path.is_file() && !path.ancestors().any(fsx::is_link) && fsx::hash_file(&path).ok() == Some(f.hash) {
                        missing.remove(&f.hash);
                        found.insert(f.hash, path);
                    }
                }
            }
        }
        let files_only = !missing.is_empty();
        let entries = if files_only { entries.into_iter().filter(|e| !e.dir && retained(e).is_file()).collect::<Vec<_>>() } else { entries };
        let need = if files_only {
            let mut size = size::Need::default();
            for entry in &entries {
                size.file(entry.file.size);
            }
            size
        } else {
            need
        };
        room(&need, (self.host.room)(parent))?;
        let stage = journal::private_dir(parent)?;
        let part = Partial { uuid: scan::volume(&stage), revision: backup.revision, path: stage.clone(), folder: owned::id_of(&stage)?, base: None };
        let stop = || !self.active() || self.cancelled(k);
        let mut done = 0;
        let last = std::cell::Cell::new(Instant::now());
        self.progress(k, State::BringingBack { bytes: 0, total: need.bytes });
        let build = (|| {
            for entry in &entries {
                if stop() {
                    return Err(Reason::Paused);
                }
                let f = &entry.file;
                let path = stage.join(&f.rel);
                if entry.dir {
                    fs::create_dir(&path)?;
                    continue;
                }
                if files_only {
                    fs::create_dir_all(path.parent().ok_or(Reason::Disk)?)?;
                }
                let saved = retained(entry);
                let mut generated = None;
                let src = if saved.is_file() {
                    saved
                } else if let Some(other) = found.get(&f.hash) {
                    other.clone()
                } else {
                    let src = by_hash.get(&f.hash).ok_or(Reason::Changed)?;
                    src.check().map_err(|_| Reason::Changed)?;
                    generated = src.made.as_ref();
                    src.path.clone()
                };
                if let Some(bytes) = generated {
                    fsx::write_atomic(&path, bytes)?
                } else {
                    if src.ancestors().any(fsx::is_link) {
                        return Err(Reason::Link);
                    }
                    let copying = || {
                        if last.get().elapsed() >= Duration::from_millis(250) {
                            let copied = path.metadata().map_or(0, |m| m.len().min(f.size));
                            self.progress(k, State::BringingBack { bytes: done + copied, total: need.bytes });
                            last.set(Instant::now());
                        }
                        stop()
                    };
                    if !fsx::copy_new_staged(&src, &path, &copying)? {
                        return Err(Reason::Paused);
                    }
                }
                if fsx::hash_file_stop(&path, &stop)?.ok_or(Reason::Paused)? != f.hash {
                    return Err(Reason::Changed);
                }
                finish_file(&path, entry)?;
                done += f.size;
                if last.get().elapsed() >= Duration::from_millis(250) || done == need.bytes {
                    self.progress(k, State::BringingBack { bytes: done, total: need.bytes });
                    last.set(Instant::now());
                }
            }
            if !files_only {
                audit_files(&stage, &entries, &mut None)?;
            }
            flush_tree(&stage, &entries.iter().collect::<Vec<_>>())?;
            if current {
                scan::closed(&folder.path)?;
            }
            let mut job = Job::plan(k.clone(), dest, &part, false, true)?;
            job.files_only = files_only;
            Ok(job)
        })();
        let job = build.inspect_err(|_| {
            let _ = journal::discard(&part.path, part.folder);
        })?;
        b.journal = Some(job);
        self.store.save(b)?;
        self.recover(b)
    }
    pub fn receive(&self, ex: &Exchange, b: &mut Book, to: DeviceId, card: &Card, conflict: bool) -> Result<()> {
        let key = Key { device: peer(to), id: card.id.clone() };
        let tag = key.tag();
        let stop = || !ex.valid(Some(to)) || self.cancelled(&key);
        let refresh = if conflict && !b.pairs[&tag].restored && b.pairs[&tag].conflict.is_some() {
            // Prefer this peer's own copy. Two peers can converge on a
            // single revision, freeing one copy for their next divergence.
            // Never mutate a folder still named by another question.
            let shown = b.pairs[&tag].conflict.as_ref();
            b.open_copies
                .get(&card.id)
                .into_iter()
                .flatten()
                .filter_map(|(id, rev)| {
                    let f = b.local.get(id)?;
                    (f.registered
                        && f.card.error.is_none()
                        && f.card.revision == *rev
                        && !b.recovering(id)
                        && !b.rescued.contains(id)
                        && owned::is_same(&f.path, f.identity)
                        && !b.issued.contains_key(id)
                        && !b.parent.contains_key(id)
                        && !b.pairs.iter().any(|(other, p)| other != &tag && p.conflict.as_ref() == Some(&f.path)))
                    .then_some((Some(&f.path) != shown, id))
                })
                .min()
                .map(|(_, id)| id.clone())
        } else {
            None
        };
        let local = b.local.get(refresh.as_ref().unwrap_or(&card.id)).cloned();
        let cache = local.as_ref().map(|l| self.store.sources(l)).transpose()?.unwrap_or_default();
        let rules = local::Rules::from(local.as_ref().map(|f| f.path.as_path()), &cache)?;
        let bytes = card.bytes.ok_or(Reason::SizeUnknown)?;
        let mut entries = Vec::new();
        let mut budget = 128usize << 20;
        let pages = (card.count as usize).div_ceil(PAGE);
        let same = if pages > 1 && local.as_ref().is_some_and(|f| Some(f.card.revision) == card.common) {
            ex.call(to, Ask::Unchanged(card.id.clone(), card.revision, card.common.unwrap())).unwrap_or_default()
        } else {
            Vec::new()
        };
        for n in 0..pages {
            if stop() {
                return Err(Reason::Paused);
            }
            if same.get(n) == Some(&1) {
                let end = ((n + 1) * PAGE).min(card.count as usize);
                let reuse = cache.get(n * PAGE..end).ok_or(Reason::Invalid)?;
                entries.extend(reuse.iter().map(|s| s.entry.clone()));
                continue;
            }
            let request = if local.is_none() { Ask::Get } else { Ask::Manifest };
            let data = ex.call(to, request(card.id.clone(), card.revision, n as u32))?;
            budget = budget.checked_sub(data.len()).ok_or(Reason::TooLarge)?;
            let page: Vec<Entry> = postcard::from_bytes(&data)?;
            if page.len() != (card.count as usize - entries.len()).min(PAGE) {
                return Err(Reason::Invalid);
            }
            if let Some(bad) = page.iter().find(|entry| !scan::name(&entry.file.rel)) {
                b.pairs.entry(tag.clone()).or_default().item = Some(bad.file.rel.chars().take(260).collect());
                return Err(Reason::Name);
            }
            entries.extend(page);
        }

        if digest(&entries) != card.revision {
            return Err(Reason::Invalid);
        }
        let mut diff = Difference::between(&cache, &entries);
        let saved = &b.pairs[&tag].saved;
        if !saved.is_empty() {
            diff.removed.retain(|i| !saved.contains(&cache[*i].entry.file.rel));
            if diff.incoming.iter().any(|i| saved.contains(&entries[*i].file.rel)) {
                return Err(Reason::SavedBeside);
            }
        }
        let pair = b.pairs.entry(tag.clone()).or_default();
        pair.package_conflict = None;
        if let Some(package) = rules.conflict(&cache, &entries, &diff) {
            // In a two-sided conflict our own outside edits are not peer edits.
            let common = pair.common.filter(|_| conflict).map(|id| self.store.manifest(id)).transpose()?;
            if common.as_ref().is_none_or(|old| rules.package_changed(&package, old, &entries)) {
                pair.package_conflict = Some(package)
            }
        }
        let conflict = conflict || pair.package_conflict.is_some();
        let base = local.as_ref().filter(|_| !conflict || refresh.is_some()).map(|f| f.card.revision);
        let mut changes = None;
        if refresh.is_some() {
            diff.check_budget(b)?;
        } else if let Some(here) = base {
            let mut delta = b.changes.get(&card.id).cloned().unwrap_or_default();
            for &i in &diff.removed {
                let e = &cache[i].entry;
                if !e.dir {
                    let removed = entries.binary_search_by(|v| v.file.rel.cmp(&e.file.rel)).is_err();
                    delta.paths.insert(e.file.rel.clone(), removed);
                }
            }
            let mut total = Counts::default();
            let mut assets = Counts::default();
            let mut settings = Counts::default();
            let mut packages = Counts::default();
            let mut count = |path: &str, change: Option<bool>| {
                let add = |c: &mut Counts| match change {
                    None => c.files += 1,
                    Some(true) => c.removed += 1,
                    Some(false) => c.replaced += 1,
                };
                add(&mut total);
                match path.split('/').next() {
                    Some("Assets") => add(&mut assets),
                    Some("ProjectSettings") => add(&mut settings),
                    Some("Packages") => add(&mut packages),
                    _ => (),
                }
            };
            for s in cache.iter().filter(|s| !s.entry.dir) {
                count(&s.entry.file.rel, None);
            }
            for (name, removed) in &delta.paths {
                count(name, Some(*removed));
            }
            let Counts { removed, replaced, files } = total;
            delta.removed = removed as usize;
            delta.replaced = replaced as usize;
            let large = |n: u32, total: u32| n > 20 && 3 * n > total;
            if pair.approved == Some((here, card.revision)) {
                delta = Changes::default();
            } else if removed > 200
                || large(removed + replaced, files)
                || large(assets.removed + assets.replaced + settings.removed + settings.replaced, assets.files + settings.files)
                || large(packages.removed + packages.replaced, packages.files)
            {
                pair.confirm = Some(State::Confirm { revision: card.revision, files, removed, replaced, assets, settings, packages });
                return Ok(());
            }
            changes = Some(delta);
            diff.check_budget(b)?
        }
        let dest = match &local {
            Some(f) if !conflict || refresh.is_some() => f.path.clone(),
            Some(f) => place(f.path.parent().ok_or(Reason::Disk)?, &card.name, " (conflict)")?,
            None => place(&self.host.destination, &card.name, "")?,
        };
        let parent = dest.parent().ok_or(Reason::Disk)?;
        if !templates::shared_place(&dest) || parent.ancestors().any(fsx::is_link) {
            return Err(Reason::Link);
        }
        scan::persistent(parent)?;
        // Both the staged copy and a retained version must be addressable.
        let staging_name = parent.join(format!(".orbiters-{}", fresh()));
        if let Some(bad) = entries.iter().find(|e| [&staging_name, &dest].iter().any(|p| p.join(&e.file.rel).to_string_lossy().encode_utf16().count() >= 260)) {
            b.pairs.entry(tag.clone()).or_default().item = Some(bad.file.rel.clone());
            return Err(Reason::Name);
        }
        let need = scan::validate(entries.iter(), None)?;
        if need.bytes != bytes {
            return Err(Reason::Invalid);
        }
        let selected: Vec<usize> = if base.is_some() { diff.incoming.clone() } else { (0..entries.len()).collect() };
        let bytes = selected.iter().map(|&i| entries[i].file.size).sum::<u64>();
        let mut partial = b.pairs.entry(tag.clone()).or_default().partial.clone();
        if let Some(p) = &partial {
            // A missing private staging directory is not a changed identity.
            // Never remove or resume in a replacement at that name.
            if !p.path.try_exists()? {
                partial = None;
                b.pairs.get_mut(&tag).unwrap().partial = None;
            }
        }
        if let Some(p) = &mut partial {
            p.folder = journal::mounted(&p.path, &p.uuid, p.folder)?;
        }
        if partial.as_ref().is_some_and(|p| p.revision != card.revision || p.base != base || p.path.parent() != Some(parent)) {
            if let Some(p) = partial.take() {
                journal::discard(&p.path, p.folder)?;
            }
            b.pairs.get_mut(&tag).unwrap().partial = None;
        }
        let mut required = size::Need::default();
        if partial.as_ref().is_some_and(|p| !owned::is_same(&p.path, p.folder)) {
            return Err(Reason::Recovery);
        }
        for &i in &selected {
            let entry = &entries[i];
            if entry.dir {
                required.folder();
                continue;
            }
            if base.is_some() && rules.translates(&entry.file.rel) {
                let prior = cache.binary_search_by(|s| s.entry.file.rel.cmp(&entry.file.rel)).map_err(|_| Reason::Package)?;
                required.file(entry.file.size.saturating_add(cache[prior].local.as_ref().map_or(0, |v| v.len() as u64)));
            }
            let credit = if let Some(p) = &partial {
                let path = p.path.join(&entry.file.rel);
                if path.ancestors().take_while(|a| *a != parent).any(fsx::is_link) {
                    return Err(Reason::Link);
                }
                fs::metadata(path).map_or(0, |m| m.len())
            } else {
                0
            };
            required.file(entry.file.size.saturating_sub(credit));
        }
        let free = (self.host.room)(parent);
        let pair = b.pairs.entry(tag.clone()).or_default();
        pair.required = free.as_ref().map(|r| required.room(r.unit));
        pair.free = free.as_ref().map(|r| r.free);
        room(&required, free)?;
        let part = if let Some(part) = partial {
            part
        } else {
            fs::create_dir_all(parent)?;
            let stage = journal::private_dir(parent)?;
            let p = Partial { uuid: scan::volume(&stage), base, revision: card.revision, path: stage.clone(), folder: owned::id_of(&stage)? };
            b.pairs.get_mut(&tag).unwrap().partial = Some(p.clone());
            self.store.save(b)?;
            p
        };
        let by_hash: std::collections::HashMap<_, _> = cache.iter().filter(|s| !s.entry.dir).map(|s| (s.entry.file.hash, s)).collect();
        let stage = &part.path;
        let mut done = 0;
        let mut last = Instant::now() - Duration::from_secs(2);
        let mut progress = |n: u64| {
            let first_bytes = done == 0 && n > 0;
            done += n;
            if first_bytes || last.elapsed() >= Duration::from_millis(250) || done == bytes {
                self.progress(&key, State::Copying { bytes: done, total: bytes });
                last = Instant::now();
            }
        };
        let mut todo = Vec::new();
        for &i in &selected {
            let e = &entries[i];
            if stop() {
                return Err(Reason::Paused);
            }
            let f = &e.file;
            let path = stage.join(&f.rel);
            if fsx::is_link(&path) {
                return Err(Reason::Link);
            }
            if base.is_some() {
                if path.ancestors().take_while(|a| *a != parent).any(fsx::is_link) {
                    return Err(Reason::Link);
                }
                fs::create_dir_all(path.parent().ok_or(Reason::Name)?)?;
            }
            if e.dir {
                if !path.is_dir() {
                    fs::create_dir(&path)?
                }
                continue;
            }
            if !path.try_exists()? {
                if let Some(src) = by_hash.get(&f.hash) {
                    src.check()?;
                    if let Some(bytes) = &src.made {
                        fsx::write_atomic(&path, bytes)?
                    } else if !fsx::copy_new_staged(&src.path, &path, &stop)? {
                        return Err(Reason::Paused);
                    }
                    #[cfg(test)]
                    self.staged.fetch_add(f.size, std::sync::atomic::Ordering::Relaxed);
                } else {
                    fs::File::create_new(&path)?;
                }
            }
            let len = fs::metadata(&path)?.len();
            if len > f.size {
                return Err(Reason::Invalid);
            }
            if len < f.size {
                todo.push((i as u32, len, f.size - len));
            }
            progress(len);
        }
        drop(by_hash);

        let mut at = 0;
        while at < todo.len() {
            let mut parts = Vec::new();
            let mut left = CHUNK;
            while left > 0 && parts.len() < PAGE && at < todo.len() {
                let (index, offset, rest) = &mut todo[at];
                let take = (*rest).min(left);
                parts.push((*index, *offset, take as u32));
                *rest -= take;
                *offset += take;
                left -= take;
                if *rest == 0 {
                    at += 1
                }
            }
            if stop() {
                return Err(Reason::Paused);
            }
            let data = ex.call(to, Ask::Bytes(card.id.clone(), card.revision, parts.clone()))?;
            if data.len() as u64 != CHUNK - left || stop() {
                return Err(Reason::Changed);
            }
            let mut start = 0;
            for (i, offset, n) in parts {
                let path = stage.join(&entries[i as usize].file.rel);
                if path.ancestors().take_while(|p| *p != parent).any(fsx::is_link) {
                    return Err(Reason::Link);
                }
                let mut out = fs::OpenOptions::new().append(true).open(&path)?;
                if out.metadata()?.len() != offset {
                    return Err(Reason::Changed);
                }
                out.write_all(&data[start..start + n as usize])?;
                #[cfg(test)]
                self.staged.fetch_add(n as u64, std::sync::atomic::Ordering::Relaxed);
                start += n as usize;
                progress(n as u64);
            }
        }
        audit_files(stage, &entries, &mut b.pairs.get_mut(&tag).unwrap().item)?;
        self.store.keep(card.revision, &entries)?;
        let mut localized = Vec::new();
        for &i in &selected {
            let e = &mut entries[i];
            let path = stage.join(&e.file.rel);
            if stop() {
                return Err(Reason::Paused);
            }
            if e.dir {
                sync_dir(&path)?;
                continue;
            }
            if fsx::is_link(&path) || fsx::hash_file_stop(&path, &stop)?.ok_or(Reason::Paused)? != e.file.hash {
                journal::discard(stage, part.folder)?;
                b.pairs.get_mut(&tag).unwrap().partial = None;
                return Err(Reason::Invalid);
            }
            if base.is_some() && rules.translates(&e.file.rel) {
                match rules.translate(&e.file.rel, &fs::read(&path)?)? {
                    Ok(Some(bytes)) => {
                        // Keep the verified portable files resumable until the
                        // journal commits. Only this local variant enters Unity.
                        let local = stage.join(fresh());
                        fsx::write_atomic(&local, &bytes)?;
                        finish_file(&local, e)?;
                        localized.push((path, local, *blake3::hash(&bytes).as_bytes()));
                        continue;
                    }
                    Ok(None) => (),
                    Err(package) => {
                        b.pairs.get_mut(&tag).unwrap().package_conflict = Some(package);
                        return Err(Reason::PackageConflict);
                    }
                }
            }
            finish_file(&path, e)?;
        }
        flush_tree(stage, &selected.iter().map(|&i| &entries[i]).collect::<Vec<_>>())?;
        if stop() {
            return Err(Reason::Paused);
        }
        let mut job = if let Some(folder) = local.as_ref().filter(|_| base.is_some()) {
            Job::update(key.clone(), folder, &part, &cache, &entries, &diff)?
        } else {
            Job::plan(key.clone(), dest, &part, conflict, false)?
        };
        for (portable, local, hash) in localized {
            job.use_local(&portable, local, hash).inspect_err(|_| job.discard_unused())?;
        }
        job.conflict = conflict;
        job.refresh = refresh;
        job.changes = changes;
        job.version = if conflict { Some(card.version.clone()) } else { Some(b.pairs[&tag].resolve.clone().unwrap_or_else(|| card.version.clone())) };
        if let (Some(old), Some(version), Some(folder)) = (&mut job.old, &job.version, &local) {
            old.decision = version.new_decision(&folder.card.version);
        }
        job.package_conflict = b.pairs[&tag].package_conflict.clone();
        let prepared = if b.pairs[&tag].saved.is_empty()
            && base.is_some()
            && !diff.removed.iter().any(|&i| cache[i].entry.file.rel.starts_with("Packages/"))
            && !diff.incoming.iter().any(|&i| entries[i].file.rel.starts_with("Packages/") || !entries[i].file.rel.is_ascii())
        {
            Some(Prepared { cache, entries, diff })
        } else {
            None
        };
        if stop() {
            job.discard_unused();
            return Err(Reason::Paused);
        }
        if local.is_none() {
            ex.call(to, Ask::Got(card.id.clone(), card.revision))?;
            if stop() {
                return Err(Reason::Paused);
            }
        }
        b.journal = Some(job);
        self.store.save(b)?;
        self.apply(b, prepared)
    }
}
fn finish_file(path: &Path, e: &Entry) -> Result<()> {
    // On macOS File::sync_all asks the *whole drive* to flush its
    // hardware cache. Queue each file with fsync, then issue the drive
    // barrier once below, before publishing the durable intent.
    #[cfg(target_os = "macos")]
    {
        use std::os::fd::AsRawFd;
        attributes(&path, e)?;
        let file = fs::File::open(&path)?;
        // SAFETY: the handle stays open throughout fsync.
        if unsafe { libc::fsync(file.as_raw_fd()) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        // A Windows read handle cannot flush. Read-only partials
        // completed this step on the previous attempt.
        if !path.metadata()?.permissions().readonly() {
            fs::OpenOptions::new().write(true).open(&path)?.sync_all()?;
        }
        attributes(&path, e)?;
    }

    Ok(())
}
fn flush_tree(stage: &Path, entries: &[&Entry]) -> Result<()> {
    let mut parents = HashSet::new();
    for e in entries {
        let path = stage.join(&e.file.rel);
        for p in path.ancestors().skip(1).take_while(|a| *a != stage) {
            if !parents.insert(p.to_path_buf()) {
                break;
            }
        }
    }
    for p in parents {
        sync_dir(&p)?
    }
    sync_dir(stage)?;
    #[cfg(target_os = "macos")]
    if let Some(file) = entries.iter().find(|e| !e.dir) {
        fs::File::open(stage.join(&file.file.rel))?.sync_all()?
    }
    Ok(())
}
