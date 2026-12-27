//! Asking the other devices: their index, page by page into [`RemoteStore`]; a thumbnail; an original or a whole 3D capture,
//! into the link's blob folder first (resumable, verified), then into its place ([`crate::place`]).
//!
//! Every request is one the link answers on a direct path only (index pages, "have these ready") or a blob (direct only):
//! nothing personal goes on a relay, and nothing at all goes through Orbiters' server. Nothing a peer sends is taken on its
//! word (review B04–B06): each blob is fetched with the size this device expects (a thumbnail at most [`MAX_THUMB`], a file
//! list at most [`MAX_MANIFEST_BYTES`], a picture exactly its indexed size, a capture's file exactly its listed size), a file
//! list must be the one the capture's id names, and sizes add up with checked sums. Cancelling is dropping the future: what
//! arrived of a blob stays in its partial file, and the next try resumes from there.

use crate::capture::{Manifest, MAX_MANIFEST_BYTES};
use crate::db::Db;
use crate::holder::MAX_THUMB;
use crate::place::{self, Staging};
use crate::remote::{DeviceKey, Refused, RemoteStore};
use crate::wire::{self, PrepareAsk, PrepareReply, Ready};
use crate::{hex, Entry, Id, Kind};
use orbiters_link::{BlobError, DeviceId, FetchReason, Link, LinkError, PeerPath, Reply, Size};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ClientError {
    /// No direct path to any device holding it: "direct connection not possible right now".
    #[error("direct connection not possible right now")]
    NotDirect,
    /// None of the devices holding it can be reached: "offline".
    #[error("offline")]
    Offline,
    /// The holder is still making it (a thumbnail, a capture's file list): ask again in a moment.
    #[error("not ready yet")]
    NotYet,
    /// No device holds it any more.
    #[error("no device has it any more")]
    Gone,
    #[error("the network is metered")]
    Metered,
    #[error("not enough free space: {needed} bytes needed")]
    NoSpace { needed: u64 },
    #[error("the other device is busy")]
    Busy,
    /// The other device's app does not speak this (older).
    #[error("the other device's app is older")]
    Older,
    #[error("what arrived was not right: {0}")]
    Malformed(String),
    #[error("{0}")]
    Io(String),
}

fn link_error(e: LinkError) -> ClientError {
    match e {
        LinkError::NotDirect => ClientError::NotDirect,
        LinkError::Unreachable | LinkError::OutboundOnly | LinkError::BothOutboundOnly | LinkError::Timeout | LinkError::Closed(_) | LinkError::NotApproved | LinkError::Stopped | LinkError::CalledOff | LinkError::Start(_) => ClientError::Offline,
        LinkError::TooLarge | LinkError::Protocol(_) => ClientError::Malformed(e.to_string()),
    }
}

fn blob_error(e: BlobError) -> ClientError {
    match e {
        BlobError::NotDirect => ClientError::NotDirect,
        BlobError::NotFound => ClientError::Gone,
        BlobError::Busy => ClientError::Busy,
        BlobError::Metered => ClientError::Metered,
        BlobError::NoSpace { needed } => ClientError::NoSpace { needed },
        BlobError::Link(l) => link_error(l),
        BlobError::Interrupted => ClientError::Offline,
        BlobError::TooLarge | BlobError::Corrupt | BlobError::Protocol(_) => ClientError::Malformed(e.to_string()),
        BlobError::Io(s) => ClientError::Io(s),
    }
}

/// Of two failures, the one to say: a reason the person can act on before "offline".
fn worse(a: Option<ClientError>, b: ClientError) -> Option<ClientError> {
    let rank = |e: &ClientError| match e {
        ClientError::NoSpace { .. } => 9,
        ClientError::Metered => 8,
        ClientError::Malformed(_) | ClientError::Io(_) => 7,
        ClientError::Busy => 6,
        ClientError::NotYet => 5,
        ClientError::NotDirect => 4,
        ClientError::Older => 3,
        ClientError::Offline => 2,
        ClientError::Gone => 1,
    };
    Some(match a {
        Some(a) if rank(&a) >= rank(&b) => a,
        _ => b,
    })
}

pub fn device_id(key: &DeviceKey) -> Option<DeviceId> {
    DeviceId::from_bytes(key).ok()
}

/// Holders in the order to try: those reached directly now first, then the others (they may connect when asked).
pub fn by_reach(link: &Link, holders: &[DeviceKey]) -> Vec<DeviceId> {
    let status = link.status().borrow().clone();
    let mut ids: Vec<(u8, DeviceId)> = holders
        .iter()
        .filter_map(device_id)
        .map(|id| {
            let rank = match status.peers.get(&id) {
                Some(PeerPath::Direct { .. }) => 0,
                None | Some(PeerPath::Offline) => 1,
                Some(PeerPath::Relayed { .. }) => 2,
                Some(PeerPath::Unreachable) => 3,
            };
            (rank, id)
        })
        .collect();
    ids.sort_by_key(|x| x.0);
    ids.into_iter().map(|x| x.1).collect()
}

/// Reads `peer`'s index into `store` from where it stopped, at most `max_pages` pages. Whether it reached the head.
pub async fn read_index(link: &Link, peer: DeviceId, store: &Mutex<RemoteStore>, max_pages: usize) -> Result<bool, ClientError> {
    read_index_detailed(link, peer, store, max_pages).await.map_err(|(error, _)| error)
}

/// A fixed diagnostic alongside the UI error. Never log peer-supplied strings or paths.
pub async fn read_index_detailed(link: &Link, peer: DeviceId, store: &Mutex<RemoteStore>, max_pages: usize) -> Result<bool, (ClientError, &'static str)> {
    let key = *peer.as_bytes();
    let mut busy = 0;
    for _ in 0..max_pages.max(1) {
        let ask = store.lock().unwrap_or_else(|p| p.into_inner()).ask_for(&key);
        let reply = link.call(peer, orbiters_link::wire::PICTURE_INDEX, &wire::encode(&ask)).await.map_err(|e| {
            let why = match &e {
                LinkError::Closed(_) => "connection closed",
                LinkError::Timeout => "request timed out",
                LinkError::NotDirect => "lost direct path",
                LinkError::NotApproved => "peer no longer approved",
                LinkError::Protocol(_) | LinkError::TooLarge => "invalid RPC frame",
                LinkError::Stopped | LinkError::CalledOff | LinkError::Start(_) => "link unavailable",
                _ => "could not reach peer",
            };
            (link_error(e), why)
        })?;
        let body = match reply {
            Reply::Ok(b) => b,
            Reply::Busy if busy < 5 => {
                busy += 1;
                tokio::time::sleep(Duration::from_millis(200 * busy)).await;
                continue;
            }
            Reply::Busy => return Err((ClientError::Busy, "index busy")),
            Reply::Ignored | Reply::Version(_) => return Err((ClientError::Older, "unsupported index version")),
            Reply::NotApproved => return Err((ClientError::Offline, "roster lease or membership refused")),
            Reply::Failed(why) if why == "not ready" => return Err((ClientError::NotYet, "holder not ready")),
            Reply::Failed(why) => return Err((ClientError::Malformed(why), "request rejected")),
        };
        let page = wire::decode_page(&body).ok_or_else(|| (ClientError::Malformed("not an index page".into()), "invalid page encoding"))?;
        match store.lock().unwrap_or_else(|p| p.into_inner()).apply(&key, page) {
            Ok(true) => {}
            Ok(false) => return Ok(true),
            Err(Refused::Stale) => {}
            Err(Refused::Malformed) => return Err((ClientError::Malformed("an index page out of its bounds".into()), "page validation failed")),
        }
    }
    Ok(false)
}

/// "Have these ready" asked of `peer`.
pub async fn prepare(link: &Link, peer: DeviceId, thumbs: Vec<Id>, captures: Vec<Id>) -> Result<PrepareReply, ClientError> {
    let ask = PrepareAsk { v: wire::VERSION, thumbs, captures };
    match link.call(peer, orbiters_link::wire::PICTURE_PREPARE, &wire::encode(&ask)).await.map_err(link_error)? {
        Reply::Ok(b) => wire::decode_prepared(&b).ok_or_else(|| ClientError::Malformed("not a prepare answer".into())),
        Reply::Busy => Err(ClientError::Busy),
        Reply::Ignored | Reply::Version(_) => Err(ClientError::Older),
        Reply::NotApproved => Err(ClientError::Offline),
        Reply::Failed(why) if why == "not ready" => Err(ClientError::NotYet),
        Reply::Failed(why) => Err(ClientError::Malformed(why)),
    }
}

/// The thumbnail of `entry`, from the first holder that has it ready: its hash and the file in the blob folder. At most
/// [`MAX_THUMB`] bytes, whatever the holder says (a cached file over it is refused and removed).
pub async fn thumbnail(link: &Link, holders: &[DeviceKey], entry: &Entry) -> Result<(Id, PathBuf), ClientError> {
    let mut failed = None;
    for holder in by_reach(link, holders) {
        let hash = match entry.thumb {
            Some(h) => h,
            None => match prepare(link, holder, vec![entry.id], vec![]).await {
                Ok(r) => match r.thumbs.first().map(|t| t.1) {
                    Some(Ready::Blob(h, _)) => h,
                    Some(Ready::Pending) => {
                        failed = worse(failed, ClientError::NotYet);
                        continue;
                    }
                    Some(Ready::Failed) => {
                        failed = worse(failed, ClientError::Malformed("no thumbnail".into()));
                        continue;
                    }
                    Some(Ready::Unknown) | None => {
                        failed = worse(failed, ClientError::Gone);
                        continue;
                    }
                },
                Err(e) => {
                    failed = worse(failed, e);
                    continue;
                }
            },
        };
        match link.fetch_blob_sized(holder, hash, FetchReason::Background, Size::AtMost(MAX_THUMB as u64)).await {
            Ok(path) => return Ok((hash, path)),
            Err(e) => failed = worse(failed, blob_error(e)),
        }
    }
    Err(failed.unwrap_or(ClientError::Gone))
}

/// Where a blob being fetched grows (the link's `partial` folder): its length is the progress.
pub fn partial_of(blob_dir: &Path, hash: &Id) -> PathBuf {
    blob_dir.join("partial").join(format!("{}.part", hex(hash)))
}

/// One blob of a known size from the first holder that gives it, with `progress(bytes done)` every 200 ms meanwhile.
async fn blob(link: &Link, holders: &[DeviceId], hash: Id, size: Size, why: FetchReason, blob_dir: &Path, progress: &(dyn Fn(u64) + Sync)) -> Result<(PathBuf, DeviceId), ClientError> {
    let mut failed = None;
    for holder in holders {
        let fetch = link.fetch_blob_sized(*holder, hash, why, size);
        tokio::pin!(fetch);
        let part = partial_of(blob_dir, &hash);
        let got = loop {
            tokio::select! {
                r = &mut fetch => break r,
                () = tokio::time::sleep(Duration::from_millis(200)) => progress(std::fs::metadata(&part).map_or(0, |m| m.len())),
            }
        };
        match got {
            Ok(path) => return Ok((path, *holder)),
            // Something the person must act on: no use asking another device.
            Err(BlobError::NoSpace { needed }) => return Err(ClientError::NoSpace { needed }),
            Err(BlobError::Metered) => return Err(ClientError::Metered),
            Err(e) => failed = worse(failed, blob_error(e)),
        }
    }
    Err(failed.unwrap_or(ClientError::Gone))
}

/// What an original arrived as, in the blob folder: a picture's file, or a capture's checked file list (its files' blobs
/// are there too); and the devices whose bytes it is made of (each must still be a member when it is published: B07).
pub enum Arrived {
    Picture(PathBuf, Vec<DeviceKey>),
    Capture(Manifest, Vec<DeviceKey>),
}

/// Fetches `entry` whole from its holders into the blob folder, with `progress(done, total)`. A capture: its file list
/// (asked for, written by the holder, waited for up to a minute), checked to be the one its id names, its whole size checked
/// against the free space of where it will be placed (`free(dest)`, with the link's margin; unknown free space refuses)
/// before anything, then every file at its listed size; whole or an error.
#[allow(clippy::too_many_arguments)]
pub async fn original(
    link: &Link,
    holders: &[DeviceKey],
    entry: &Entry,
    why: FetchReason,
    blob_dir: &Path,
    dest: &Path,
    free: &(dyn Fn(&Path) -> Option<u64> + Sync),
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<Arrived, ClientError> {
    original_tracking(link, holders, entry, why, blob_dir, dest, free, progress, &|_| {}).await
}

/// Report which actual blob is being fetched, including capture manifests and
/// members, so an explicit cancel can discard that partial after the wait ends.
#[allow(clippy::too_many_arguments)]
pub async fn original_tracking(
    link: &Link,
    holders: &[DeviceKey],
    entry: &Entry,
    why: FetchReason,
    blob_dir: &Path,
    dest: &Path,
    free: &(dyn Fn(&Path) -> Option<u64> + Sync),
    progress: &(dyn Fn(u64, u64) + Sync),
    started: &(dyn Fn(Id) + Sync),
) -> Result<Arrived, ClientError> {
    let order = by_reach(link, holders);
    if order.is_empty() {
        return Err(ClientError::Gone);
    }
    if entry.kind != Kind::Capture {
        let total = entry.bytes;
        if free(dest).is_none_or(|f| f < total.saturating_add(orbiters_link::DISK_MARGIN)) {
            return Err(ClientError::NoSpace { needed: total });
        }
        started(entry.id);
        let (path, from) = blob(link, &order, entry.id, Size::Exactly(total), why, blob_dir, &|d| progress(d, total)).await?;
        progress(total, total);
        return Ok(Arrived::Picture(path, vec![*from.as_bytes()]));
    }
    // A capture: its file list first.
    let mut failed = None;
    let mut manifest = None;
    'holders: for holder in &order {
        for wait in 0..60u64 {
            match prepare(link, *holder, vec![], vec![entry.id]).await {
                Ok(r) => match r.captures.first().map(|c| c.1) {
                    Some(Ready::Blob(h, _)) => {
                        started(h);
                        match blob(link, &[*holder], h, Size::AtMost(MAX_MANIFEST_BYTES), why, blob_dir, &|_| {}).await {
                            Ok((p, _)) => {
                                let small = std::fs::metadata(&p).is_ok_and(|m| m.len() <= MAX_MANIFEST_BYTES);
                                let m = small.then(|| std::fs::read(&p).ok()).flatten().and_then(|b| Manifest::from_bytes(&b)).filter(|m| m.id() == entry.id);
                                let _ = std::fs::remove_file(&p);
                                match m {
                                    Some(m) => {
                                        manifest = Some((m, *holder));
                                        break 'holders;
                                    }
                                    None => failed = worse(failed, ClientError::Malformed("not the capture's file list".into())),
                                }
                            }
                            Err(e) => failed = worse(failed, e),
                        }
                        continue 'holders;
                    }
                    Some(Ready::Pending) => tokio::time::sleep(Duration::from_millis(250 + wait * 50)).await,
                    Some(Ready::Unknown) | None => {
                        failed = worse(failed, ClientError::Gone);
                        continue 'holders;
                    }
                    Some(Ready::Failed) => {
                        failed = worse(failed, ClientError::Malformed("its file list could not be made".into()));
                        continue 'holders;
                    }
                },
                Err(e) => {
                    failed = worse(failed, e);
                    continue 'holders;
                }
            }
        }
        failed = worse(failed, ClientError::NotYet);
    }
    let Some((manifest, holder)) = manifest else { return Err(failed.unwrap_or(ClientError::Gone)) };
    // AGENTS.md's preflight: the whole size (checked sum) on the destination's volume, before the first byte.
    let total = manifest.bytes().ok_or_else(|| ClientError::Malformed("sizes that do not add up".into()))?;
    // Its whole size is the one its index said (what space was reserved for): another is not this capture's list (B05).
    if total != entry.bytes {
        return Err(ClientError::Malformed("a file list of another size than its index says".into()));
    }
    let needed = total.saturating_add(orbiters_link::DISK_MARGIN);
    if free(dest).is_none_or(|f| f < needed) || free(blob_dir).is_none_or(|f| f < needed) {
        return Err(ClientError::NoSpace { needed: total });
    }
    let mut done = 0u64;
    let first: Vec<DeviceId> = std::iter::once(holder).chain(order.iter().copied().filter(|h| *h != holder)).collect();
    let mut from: Vec<DeviceKey> = vec![*holder.as_bytes()];
    for f in &manifest.files {
        let base = done;
        started(f.hash);
        let (_, by) = blob(link, &first, f.hash, Size::Exactly(f.size), why, blob_dir, &|d| progress(base.saturating_add(d), total)).await?;
        if !from.contains(by.as_bytes()) {
            from.push(*by.as_bytes());
        }
        done = done.saturating_add(f.size);
        progress(done, total);
    }
    Ok(Arrived::Capture(manifest, from))
}

/// Places a fetched picture: complete and checked in a staging folder of its own on `dir`'s volume, then published under a
/// free name, `commit()` asked right before (never a partial file under a final name: [`place::publish_file`]); the blob is
/// then removed from the link's folder.
#[allow(clippy::too_many_arguments)]
pub fn place_picture(db: &Arc<Db>, blob: &Path, id: &Id, staging_parent: &Path, dir: &place::Dest, name: &str, stop: &dyn Fn() -> bool, commit: &dyn Fn() -> bool) -> std::io::Result<PathBuf> {
    let done = place::publish_file(db, blob, staging_parent, dir, name, id, stop, commit)?;
    let _ = std::fs::remove_file(blob);
    Ok(done)
}

/// Places a fetched capture: put together and checked whole in a staging folder of its own under `staging_parent` (the
/// destination's volume: every file's size and hash, and the capture's format, `valid`), then published by ONE rename of
/// that complete folder to a new name in `dir`, `commit()` asked right before (B02, B07); its blobs are then removed from
/// the link's folder. On any failure the staging folder is what goes; nothing in `dir` is touched.
#[allow(clippy::too_many_arguments)]
pub fn place_capture(db: &Arc<Db>, manifest: &Manifest, blob_dir: &Path, staging_parent: &Path, dir: &place::Dest, name: &str, valid: &dyn Fn(&Path) -> bool, stop: &dyn Fn() -> bool, commit: &dyn Fn() -> bool) -> std::io::Result<PathBuf> {
    let staging = Staging::new(db, staging_parent)?;
    crate::capture::assemble(manifest, &|h| Some(blob_dir.join(hex(h))), &staging.path, valid, stop)?;
    let done = staging.publish(dir, name, commit)?;
    for f in &manifest.files {
        let _ = std::fs::remove_file(blob_dir.join(hex(&f.hash)));
    }
    Ok(done)
}
