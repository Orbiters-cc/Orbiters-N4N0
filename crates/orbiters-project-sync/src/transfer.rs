use super::*;
use journal::Job;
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
fn audit(stage: &Path) -> Result<()> {
    let packages = stage.join("Packages");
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
        let v: serde_json::Value = serde_json::from_slice(&fs::read(&file)?).map_err(|_| Reason::Package)?;
        for section in ["dependencies", "locked", "vpmDependencies"] {
            for (name, dep) in v[section].as_object().into_iter().flatten() {
                if !scan::name(name) || name.contains('/') {
                    return Err(Reason::Package);
                }
                let Some(value) = dep.as_str().or_else(|| dep["version"].as_str()) else { continue };
                if let Some(local) = value.strip_prefix("file:") {
                    let base = if embedded { file.parent().unwrap() } else { &packages };
                    if Path::new(local).is_absolute()
                        || local.contains([':', '\\'])
                        || base.join(local).canonicalize().ok().is_none_or(|p| !p.starts_with(stage))
                    {
                        return Err(Reason::Package);
                    }
                }
            }
        }
    }
    Ok(())
}
fn attributes(path: &Path, e: &Entry) -> Result<()> {
    let mut perm = fs::metadata(path)?.permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        perm.set_mode(if e.exec { 0o755 } else { 0o644 });
    }
    perm.set_readonly(e.readonly);
    fs::set_permissions(path, perm)?;
    Ok(())
}

impl Service {
    pub fn recover(&self, b: &mut Book) -> Result<()> {
        if let Some(job) = b.journal.clone() {
            job.apply(|_| Ok(()))?;
            job.finish(b)?;
            self.store.save(b)?;
            if job.old.is_some() {
                let _ = fs::remove_dir(&job.stage);
            }
            self.register(b, &job.key, &job.dest)?;
        }
        Ok(())
    }
    pub fn register(&self, b: &mut Book, key: &Key, path: &Path) -> Result<()> {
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
        if !(self.host.restore)(path, folder.identity) {
            return Err(Reason::Restore);
        }
        // Advertise the actual post-restore state and prime the new file identities.
        let mut sources = scan::read(path, None, &|| !self.active())?;
        if cfg!(windows) {
            if let Ok(manifest) = self.store.read::<Vec<Entry>>(&orbiters_pictures::hex(&folder.card.revision)) {
                for s in &mut sources {
                    if let Ok(i) = manifest.binary_search_by(|e| e.file.rel.cmp(&s.entry.file.rel)) {
                        s.entry.exec = manifest[i].exec;
                    }
                }
            }
        }
        self.store.publish(&sources, folder)?;
        pair.restore = None;
        pair.issue = None;
        b.generation = b.generation.wrapping_add(1);
        self.store.save(b)
    }
    pub fn bring_back(&self, b: &mut Book, k: &Key) -> Result<()> {
        let backup = b.pairs.get(&k.tag()).and_then(|p| p.backups.last()).ok_or(Reason::Missing)?;
        let folder = b.local.get(&k.id).ok_or(Reason::Missing)?;
        let dest = place(backup.path.parent().ok_or(Reason::Disk)?, &folder.card.name, " (recovered)")?;
        let part = Partial { revision: [0; 32], path: backup.path.clone(), folder: backup.identity };
        b.journal = Some(Job::plan(k.clone(), dest, &part, None, false, true)?);
        self.store.save(b)?;
        self.recover(b)
    }
    pub fn receive(&self, ex: &Exchange, b: &mut Book, to: DeviceId, card: &Card, conflict: bool) -> Result<()> {
        let key = Key { device: peer(to), id: card.id.clone() };
        let tag = key.tag();
        let stop = || !ex.valid(Some(to)) || self.cancelled(&key);
        let local = b.local.get(&card.id).cloned();
        let dest = match &local {
            Some(f) if !conflict => f.path.clone(),
            Some(f) => place(f.path.parent().ok_or(Reason::Disk)?, &card.name, " (conflict)")?,
            None => place(&self.host.destination, &card.name, "")?,
        };
        let parent = dest.parent().ok_or(Reason::Disk)?;
        if !templates::shared_place(&dest) || parent.ancestors().any(fsx::is_link) {
            return Err(Reason::Link);
        }
        let bytes = card.bytes.ok_or(Reason::SizeUnknown)?;
        let mut entries = Vec::new();
        for n in 0..(card.count as usize).div_ceil(PAGE) {
            if stop() {
                return Err(Reason::Paused);
            }
            let data = ex.call(to, Ask::Manifest(card.id.clone(), card.revision, n as u32))?;
            let page: Vec<Entry> = postcard::from_bytes(&data)?;
            if page.len() != (card.count as usize - entries.len()).min(PAGE) {
                return Err(Reason::Invalid);
            }
            entries.extend(page);
        }
        let need = scan::validate(entries.iter(), Some(&dest))?;
        if digest(&entries) != card.revision || need.bytes != bytes {
            return Err(Reason::Invalid);
        }
        let mut partial = b.pairs.entry(tag.clone()).or_default().partial.clone();
        if partial.as_ref().is_some_and(|p| p.revision != card.revision || p.path.parent() != Some(parent)) {
            if let Some(p) = partial.take() {
                journal::discard(&p.path, p.folder)?;
            }
            b.pairs.get_mut(&tag).unwrap().partial = None;
        }
        let mut required = need;
        if let Some(p) = &partial {
            if !owned::is_same(&p.path, p.folder) {
                return Err(Reason::Recovery);
            }
            required = size::Need::default();
            for entry in &entries {
                let path = p.path.join(&entry.file.rel);
                if fsx::is_link(&path) {
                    return Err(Reason::Link);
                }
                if entry.dir {
                    required.folder()
                } else {
                    required.file(entry.file.size.saturating_sub(fs::metadata(path).map_or(0, |m| m.len())))
                }
            }
        }
        room(&required, (self.host.room)(parent))?;
        let part = if let Some(part) = partial {
            part
        } else {
            fs::create_dir_all(parent)?;
            let stage = journal::private_dir(parent)?;
            let p = Partial { revision: card.revision, path: stage.clone(), folder: owned::id_of(&stage)? };
            b.pairs.get_mut(&tag).unwrap().partial = Some(p.clone());
            self.store.save(b)?;
            p
        };
        let cache = local.as_ref().map(|l| self.store.sources(l)).transpose()?.unwrap_or_default();
        let by_hash: std::collections::HashMap<_, _> = cache.iter().filter(|s| !s.entry.dir).map(|s| (s.entry.file.hash, s)).collect();
        let stage = &part.path;
        let mut done = 0;
        let mut last = Instant::now() - Duration::from_secs(2);
        let mut progress = |n: u64| {
            done += n;
            if last.elapsed() >= Duration::from_millis(250) || done == bytes {
                self.progress(&key, State::Copying { bytes: done, total: bytes });
                last = Instant::now();
            }
        };
        let mut todo = Vec::new();
        for (i, e) in entries.iter().enumerate() {
            if stop() {
                return Err(Reason::Paused);
            }
            let f = &e.file;
            let path = stage.join(&f.rel);
            if fsx::is_link(&path) {
                return Err(Reason::Link);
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
                    } else if !fsx::copy_new_stop(&src.path, &path, &stop)? {
                        return Err(Reason::Paused);
                    }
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
                start += n as usize;
                progress(n as u64);
            }
        }
        for e in &entries {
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
            attributes(&path, e)?;
            fs::File::open(&path)?.sync_all()?;
        }
        audit(stage)?;
        sync_dir(stage)?;
        self.store.keep(card.revision, &entries)?;
        drop(entries);
        let used = b.pairs.values().flat_map(|p| p.backups.iter()).map(|v| v.bytes).sum();
        let update = local.as_ref().filter(|_| !conflict).map(|f| (f, used));
        if let Some((folder, _)) = update {
            // No cached digest is sufficient to authorize replacing somebody's work.
            let check = scan::read(&folder.path, None, &stop)?;
            let found = digest(&check.into_iter().map(|s| s.entry).collect::<Vec<_>>());
            if Some(found) != b.pairs[&tag].common {
                return Err(Reason::Changed);
            }
        }
        if stop() {
            return Err(Reason::Paused);
        }
        let job = Job::plan(key.clone(), dest, &part, update, conflict, false)?;
        if stop() {
            return Err(Reason::Paused);
        }
        b.journal = Some(job);
        self.store.save(b)?;
        self.recover(b)
    }
}
