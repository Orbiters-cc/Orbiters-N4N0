//! The client names a published revision and numeric offsets only. A request
//! cannot supply a path or turn an arbitrary content hash into a file read.
use super::*;
use std::io::{Read, Seek, SeekFrom};
use worker::Exchange;

#[derive(Serialize, Deserialize)]
pub enum Ask {
    Head,
    List { generation: Option<Id>, offset: u32 },
    Manifest(String, Id, u32),
    Bytes(String, Id, Vec<(u32, u64, u32)>),
    Unchanged(String, Id, Id),
    Got(String, Id),
    Get(String, Id, u32),
}
#[derive(Serialize, Deserialize)]
pub struct Listing {
    pub generation: Id,
    pub cards: Vec<Card>,
    pub more: bool,
}
fn encode<T: Serialize>(v: &T) -> Result<Vec<u8>> {
    Ok(postcard::to_stdvec(v)?)
}

impl Exchange {
    pub fn handlers(&self, h: Handlers) -> Handlers {
        self.picture_handler(self.catalogue_handler(h))
    }
    /// All that a version before the sharp pictures answered.
    pub(crate) fn catalogue_handler(&self, h: Handlers) -> Handlers {
        let server = self.clone();
        let guard = self.clone();
        h.on_request(PROJECTS, move |from, body| {
            let server = server.clone();
            async move {
                tokio::task::spawn_blocking(move || {
                    discovery::low_priority();
                    server.serve(from, &body)
                })
                .await
                .map_err(|_| "unavailable".to_owned())?
                .map(Into::into)
                .map_err(|_| "unavailable".to_owned())
            }
        })
        .guard(PROJECTS, move || guard.valid(None))
    }

    fn serve(&self, from: DeviceId, bytes: &[u8]) -> Result<Vec<u8>> {
        if !self.valid(Some(from)) {
            return Err(Reason::Offline);
        }
        let data = self.service().ok_or(Reason::Offline)?;
        if !data.ready.load(std::sync::atomic::Ordering::Acquire) {
            return Err(Reason::Offline);
        }
        let ask: Ask = postcard::from_bytes(bytes)?;
        let device = peer(from);
        let result = match ask {
            Ask::Head => data.head(&device)?.to_vec(),
            Ask::List { generation, offset } => {
                let (mut cards, current) = {
                    let book = data.published.locked();
                    let cards = book.cards(&device);
                    let current = *blake3::hash(&encode(&cards)?).as_bytes();
                    (cards, current)
                };
                let start = offset as usize;
                if start > cards.len() {
                    return Err(Reason::Invalid);
                }
                let end = (start + 32).min(cards.len());
                for card in &mut cards[start..end] {
                    let path = data.published.locked().local.get(&card.id).map(|l| l.path.clone()).ok_or(Reason::Changed)?;
                    if card.error == Some(Reason::Recovery) {
                        continue;
                    }
                    if let Err(e) = scan::closed(&path) {
                        card.error = Some(e);
                        card.bytes = None;
                        card.cover.clear()
                    }
                }
                // Generation covers the full published list. A newly opened editor
                // is also checked at every manifest and byte request.

                if generation.is_some_and(|g| g != current) {
                    return Err(Reason::Changed);
                }
                encode(&Listing { generation: current, cards: cards[start..end].to_vec(), more: end < cards.len() })?
            }
            Ask::Get(ref id, rev, _) | Ask::Got(ref id, rev) | Ask::Manifest(ref id, rev, _) | Ask::Bytes(ref id, rev, _) | Ask::Unchanged(ref id, rev, _) => {
                let folder = {
                    let book = data.published.locked();
                    if book.rescued.contains(id) || book.recovering(id) || book.pairs.iter().any(|(t, p)| t.ends_with(id) && p.restored) {
                        return Err(Reason::Recovery);
                    }
                    book.local.get(id).cloned().ok_or(Reason::Missing)?
                };
                if !folder.registered || folder.card.error.is_some() || folder.card.revision != rev || !owned::is_same(&folder.path, folder.identity) {
                    return Err(Reason::Changed);
                }
                scan::closed(&folder.path)?;
                let get = matches!(ask, Ask::Get(..));
                let result = match ask {
                    Ask::Unchanged(_, _, base) => {
                        // Only compare with this project's acknowledged state for this peer.
                        let common = data.published.locked().pairs.get(&format!("{device}.{id}")).and_then(|p| p.common);
                        if common != Some(base) {
                            Vec::new()
                        } else {
                            let old: Vec<String> = data.store.read(&orbiters_pictures::hex(&base))?;
                            let new: Vec<String> = data.store.read(&orbiters_pictures::hex(&rev))?;
                            new.iter().enumerate().map(|(i, page)| u8::from(old.get(i) == Some(page))).collect()
                        }
                    }
                    Ask::Got(_, _) => {
                        let tag = format!("{device}.{id}");
                        if data.serving.locked().get(&tag) != Some(&(rev, (folder.count as usize).div_ceil(PAGE))) || !self.valid(Some(from)) {
                            return Err(Reason::Invalid);
                        }
                        let _guard = data.receipts.locked();
                        let mut issued: BTreeMap<String, Vec<String>> =
                            if data.host.data.join("issued").try_exists()? { data.store.read("issued")? } else { BTreeMap::new() };
                        let list = issued.entry(id.clone()).or_default();
                        if !list.contains(&device) {
                            if list.len() >= 256 {
                                return Err(Reason::TooLarge);
                            }
                            list.push(device.clone());
                            data.store.write("issued", &issued)?;
                        }
                        data.serving.locked().remove(&tag);
                        data.received.locked().insert(tag);
                        Vec::new()
                    }
                    Ask::Get(_, _, page) | Ask::Manifest(_, _, page) => {
                        let entries: Vec<_> = data.store.page(&folder, page as usize)?.into_iter().map(|s| s.entry).collect();
                        if get {
                            let tag = format!("{device}.{id}");
                            let mut serving = data.serving.locked();
                            if page > 0 && serving.get(&tag) != Some(&(rev, page as usize)) {
                                return Err(Reason::Invalid);
                            }
                            serving.insert(tag, (rev, page as usize + 1));
                        }
                        encode(&entries)?
                    }
                    Ask::Bytes(_, _, parts) => {
                        if parts.len() > PAGE {
                            return Err(Reason::Invalid);
                        }
                        let mut out = Vec::new();
                        let mut cached = None;
                        for (index, offset, n) in parts {
                            let page = index as usize / PAGE;
                            if !matches!(&cached,Some((i,_)) if *i==page) {
                                cached = Some((page, data.store.page(&folder, page)?))
                            }
                            let s = cached.as_ref().unwrap().1.get(index as usize % PAGE).ok_or(Reason::Invalid)?;
                            if s.entry.dir
                                || n == 0
                                || u64::from(n) + out.len() as u64 > CHUNK
                                || offset.checked_add(n as u64).is_none_or(|end| end > s.entry.file.size)
                            {
                                return Err(Reason::Invalid);
                            }
                            let base = out.len();
                            out.resize(base + n as usize, 0);
                            if let Some(b) = &s.made {
                                out[base..].copy_from_slice(&b[offset as usize..offset as usize + n as usize]);
                            } else {
                                s.check()?;
                                let mut f = fs::File::open(&s.path)?;
                                if !s.same_file(&f)? {
                                    return Err(Reason::Changed);
                                }
                                f.seek(SeekFrom::Start(offset))?;
                                f.read_exact(&mut out[base..])?;
                                s.check()?;
                            }
                        }
                        #[cfg(test)]
                        data.served.fetch_add(out.len() as u64, std::sync::atomic::Ordering::Relaxed);
                        out
                    }
                    _ => unreachable!(),
                };
                scan::closed(&folder.path)?;
                result
            }
        };
        if !self.valid(Some(from)) {
            return Err(Reason::Offline);
        }
        Ok(result)
    }

    pub(crate) fn call(&self, to: DeviceId, ask: Ask) -> Result<Vec<u8>> {
        self.request(to, PROJECTS, &encode(&ask)?)
    }
    pub(crate) fn request(&self, to: DeviceId, kind: orbiters_link::wire::Kind, bytes: &[u8]) -> Result<Vec<u8>> {
        if !self.valid(Some(to)) {
            return Err(Reason::Offline);
        }
        let link = self.service().and_then(|s| s.bg.upgrade()).ok_or(Reason::Offline)?;
        let reply = link.try_block_on(|link| async { link.call(to, kind, bytes).await }).map_err(|_| Reason::Offline)?.map_err(|_| Reason::Offline)?;
        if !self.valid(Some(to)) {
            return Err(Reason::Offline);
        }
        match reply {
            Reply::Ok(b) => Ok(b.to_vec()),
            Reply::Ignored | Reply::Version(_) => Err(Reason::Update),
            _ => Err(Reason::Offline),
        }
    }
    pub(crate) fn list(&self, to: DeviceId) -> Result<Vec<Card>> {
        let mut generation = None;
        let mut cards = Vec::new();
        let mut seen = HashSet::new();
        let mut budget = 4 * 1024 * 1024usize;
        loop {
            let bytes = self.call(to, Ask::List { generation, offset: cards.len() as u32 })?;
            budget = budget.checked_sub(bytes.len()).ok_or(Reason::TooLarge)?;
            let page: Listing = postcard::from_bytes(&bytes)?;
            if generation.is_some_and(|g| g != page.generation)
                || page.cards.len() > 32
                || page.more && page.cards.is_empty()
                || cards.len() + page.cards.len() > 4096
            {
                return Err(Reason::Invalid);
            }
            generation = Some(page.generation);
            for card in page.cards {
                if !card.valid() || !seen.insert(card.id.clone()) {
                    return Err(Reason::Invalid);
                }
                cards.push(card)
            }
            if !page.more {
                return Ok(cards);
            }
        }
    }
}
