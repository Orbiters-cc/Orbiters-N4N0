//! `orbiters/blobs/1`: a picture's (or a thumbnail's) bytes by BLAKE3 hash, from an offset, on a direct path only.
//!
//! The sender enforces the rule (LINK.md, "Blobs"): it answers [`BlobStatus::NotDirect`] when the connection has no
//! direct (IP) path, and otherwise binds the stream to a direct path ([`StreamAffinity::Sticky`]) before its first byte,
//! as iroh's own `stream_affinity_direct` example does. When that path closes it moves the stream to another direct
//! path, or blocks it ([`StreamAffinity::Block`]) until one comes back, and gives up after
//! [`crate::Limits::direct_path_grace`]: a blob byte is never handed to a relay path. The receiver writes only
//! `<blob dir>/partial/<hash>.part`, resumes from its length, verifies the whole file's BLAKE3 before renaming it to
//! `<blob dir>/<hash>`, and never replaces a file that is there.

use crate::admission::NOT_APPROVED;
use crate::wire::{self, BlobStatus, BLOB_REPLY, BLOB_REQUEST, VERSION};
use crate::{locked, store, DeviceId, Inner, LinkError, Refusal};
use iroh::endpoint::{Connection, RecvStream, SendStream, VarInt};
use noq::StreamAffinity;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

const CHUNK: usize = 256 * 1024;

/// What a fetch leaves free on the blob folder's disk, at least.
pub const DISK_MARGIN: u64 = 1 << 30;

/// Why a blob is fetched: what the person asked for goes on a metered network too; the rest waits for one that is not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchReason {
    /// Opened, or "Keep on this device".
    Asked,
    /// A thumbnail for the timeline, or "Keep a copy of everything".
    Background,
}

#[derive(Debug, thiserror::Error)]
pub enum BlobError {
    /// No direct path to that device now: "direct connection not possible right now".
    #[error("direct connection not possible right now")]
    NotDirect,
    #[error("that device does not have it")]
    NotFound,
    #[error("that device is busy sending")]
    Busy,
    #[error("the network is metered")]
    Metered,
    #[error("larger than allowed")]
    TooLarge,
    /// The disk would be left with less than [`DISK_MARGIN`] free: nothing was written.
    #[error("not enough free space: {needed} bytes needed")]
    NoSpace { needed: u64 },
    /// What arrived is not what was asked for: dropped.
    #[error("the file arrived damaged and was dropped")]
    Corrupt,
    /// The transfer stopped part way: what arrived is kept, and the next fetch resumes from there.
    #[error("the transfer was interrupted")]
    Interrupted,
    #[error("the other device answered unexpectedly: {0}")]
    Protocol(String),
    #[error("{0}")]
    Io(String),
    #[error(transparent)]
    Link(#[from] LinkError),
}

/// The upload budget all transfers share (a token bucket, one second deep).
pub(crate) struct Bucket {
    rate: f64,
    tokens: f64,
    last: Instant,
}

impl Bucket {
    pub(crate) fn new(bytes_per_sec: u64) -> Bucket {
        let rate = bytes_per_sec.max(16 * 1024) as f64;
        Bucket { rate, tokens: rate, last: Instant::now() }
    }

    /// Takes `n` bytes; how long to wait before sending them.
    fn take(&mut self, n: usize) -> Duration {
        let now = Instant::now();
        self.tokens = (self.tokens + now.duration_since(self.last).as_secs_f64() * self.rate).min(self.rate);
        self.last = now;
        self.tokens -= n as f64;
        if self.tokens >= 0.0 {
            Duration::ZERO
        } else {
            Duration::from_secs_f64(-self.tokens / self.rate)
        }
    }
}

pub(crate) fn hex(hash: &[u8; 32]) -> String {
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

async fn answer(send: &mut SendStream, status: BlobStatus, size: u64) {
    if send.write_all(&wire::blob_reply(status, size)).await.is_ok() {
        let _ = send.finish();
    }
}

/// The first direct path of `conn`, the selected one first.
pub(crate) fn direct_path(conn: &Connection) -> Option<noq::PathId> {
    let paths = conn.paths();
    let found = paths.iter().filter(|p| p.is_ip()).max_by_key(|p| p.is_selected()).map(|p| p.id());
    found
}

/// Serves one blob request.
pub(crate) async fn serve(inner: Arc<Inner>, conn: Connection, mut send: SendStream, mut recv: RecvStream) {
    let mut req = [0u8; BLOB_REQUEST];
    if !matches!(tokio::time::timeout(inner.limits.call_timeout, recv.read_exact(&mut req)).await, Ok(Ok(()))) {
        return;
    }
    if req[0] != VERSION {
        return answer(&mut send, BlobStatus::Version, 0).await;
    }
    let peer = conn.remote_id();
    // Counted as one request of that device for as long as it sends (its rate, its share, the global budget).
    let _admitted = match inner.admit(peer) {
        Ok(a) => a,
        Err(Refusal::NotApproved) => {
            answer(&mut send, BlobStatus::NotApproved, 0).await;
            conn.close(NOT_APPROVED, b"not approved");
            return;
        }
        Err(Refusal::Busy) => return answer(&mut send, BlobStatus::Busy, 0).await,
    };
    let hash: [u8; 32] = req[1..33].try_into().unwrap_or([0; 32]);
    let offset = u64::from_be_bytes(req[33..41].try_into().unwrap_or([0; 8]));
    let Ok(_permit) = inner.uploads.try_acquire() else { return answer(&mut send, BlobStatus::Busy, 0).await };
    // A holder may be between roster verification and installation, or
    // retiring as its computer sleeps. Neither is evidence of deletion.
    if !inner.source.still(&hash) {
        return answer(&mut send, BlobStatus::Busy, 0).await;
    }
    let Some(path) = inner.source.path_of(&hash) else {
        let status = if inner.source.still(&hash) { BlobStatus::NotFound } else { BlobStatus::Busy };
        return answer(&mut send, status, 0).await;
    };
    let mut file = match tokio::fs::File::open(&path).await {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && inner.source.still(&hash) => return answer(&mut send, BlobStatus::NotFound, 0).await,
        Err(_) => return answer(&mut send, BlobStatus::Busy, 0).await,
    };
    let Ok(size) = file.metadata().await.map(|m| m.len()) else { return answer(&mut send, BlobStatus::Busy, 0).await };
    if offset > size {
        return answer(&mut send, BlobStatus::BadOffset, size).await;
    }
    // The rule: no direct path, nothing but this refusal is sent.
    let Some(direct) = direct_path(&conn) else { return answer(&mut send, BlobStatus::NotDirect, size).await };
    let Some(_kept) = on_direct(&conn, &send, direct, inner.limits.direct_path_grace) else { return };
    let stall = inner.limits.stall_timeout;
    if !matches!(tokio::time::timeout(stall, send.write_all(&wire::blob_reply(BlobStatus::Ok, size))).await, Ok(Ok(())))
        || file.seek(std::io::SeekFrom::Start(offset)).await.is_err()
    {
        let _ = send.reset(VarInt::from_u32(3));
        return;
    }
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = match file.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => {
                let _ = send.reset(VarInt::from_u32(1));
                return;
            }
        };
        if let Some(bucket) = &inner.bucket {
            let wait = locked(bucket).take(n);
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
        }
        if inner.source.gently() {
            let wait = locked(&inner.gentle).take(n);
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
        }
        // Removed meanwhile (whatever connection this is on), or no longer served: not one more byte (review 1130, B13;
        // stream P's review B10).
        if !inner.approved(&peer) || !inner.source.still(&hash) {
            let _ = send.reset(VarInt::from_u32(4));
            conn.close(NOT_APPROVED, b"not approved");
            return;
        }
        match tokio::time::timeout(stall, send.write_all(&buf[..n])).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => return,
            Err(_) => {
                // The receiver stopped reading: the upload slot goes back (review 1130, S05).
                inner.counters.uploads_stalled.fetch_add(1, Ordering::Relaxed);
                let _ = send.reset(VarInt::from_u32(3));
                return;
            }
        }
        inner.counters.blob_bytes_sent.fetch_add(n as u64, Ordering::Relaxed);
    }
    if send.finish().is_ok() {
        // Until the receiver has everything (it may still need retransmissions), the keeper must stay; bounded.
        let _ = tokio::time::timeout(stall, send.stopped()).await;
    }
}

/// While it lives, a stream stays on a direct path ([`on_direct`]).
pub(crate) struct OnDirect(tokio::task::JoinHandle<()>);

impl Drop for OnDirect {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Binds what `send` sends to the direct path `path`, and to another when that one closes, until the answer is dropped. `None`: the
/// stream is closed. Whoever binds a stream keeps this until its bytes are there: iroh closes the paths a connection can do without,
/// often moments after it was made, and what is bound to a closed path is never sent (a call then waited its whole time).
pub(crate) fn on_direct(conn: &Connection, send: &SendStream, path: noq::PathId, grace: Duration) -> Option<OnDirect> {
    send.set_affinity(StreamAffinity::Sticky(path)).ok()?;
    Some(OnDirect(tokio::spawn(keep_direct(conn.clone(), send.clone(), path, grace))))
}

/// Moves `send` to another direct path when its own closes, blocks it while there is none, and resets it when none
/// came back within `grace` (the receiver keeps what it has and resumes later).
async fn keep_direct(conn: Connection, send: SendStream, mut direct: noq::PathId, grace: Duration) {
    let mut paths = conn.paths_stream();
    loop {
        let next = match paths.wait_closed(direct).await {
            None => return, // the connection closed
            Some(list) => list.iter().find(|p| p.is_ip()).map(|p| p.id()),
        };
        direct = match next {
            Some(id) => id,
            None => {
                if send.set_affinity(StreamAffinity::Block).is_err() {
                    return;
                }
                match tokio::time::timeout(grace, paths.wait_any(|p| p.is_ip())).await {
                    Ok(Some(p)) => p.id(),
                    Ok(None) => return,
                    Err(_) => {
                        let mut send = send;
                        let _ = send.reset(VarInt::from_u32(2));
                        return;
                    }
                }
            }
        };
        if send.set_affinity(StreamAffinity::Sticky(direct)).is_err() {
            return;
        }
    }
}

/// The size a fetch expects: what its caller knows of the blob (a picture's size in the index, a thumbnail's bound), checked
/// against the sender's announcement before a byte is written, and against a cached file too (review B04).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Exactly(u64),
    AtMost(u64),
}

impl Size {
    fn fits(self, n: u64) -> bool {
        match self {
            Size::Exactly(s) => n == s,
            Size::AtMost(m) => n <= m,
        }
    }
}

/// Fetches `hash` from `from` into `dir` (see the module's text).
pub(crate) async fn fetch(inner: &Arc<Inner>, from: DeviceId, hash: [u8; 32], why: FetchReason, size: Size, dir: &Path) -> Result<PathBuf, BlobError> {
    let name = hex(&hash);
    let done = dir.join(&name);
    let partial = dir.join("partial");
    let (a, b) = (dir.to_path_buf(), partial.clone());
    blocking(move || store::check_dir(&a).and_then(|()| store::check_dir(&b))).await?;
    if cached(&done, &hash, size).await? {
        return Ok(done);
    }
    if why == FetchReason::Background && inner.cost.metered() {
        return Err(BlobError::Metered);
    }
    let lock = locked(&inner.fetching).entry(hash).or_default().clone();
    let _forget = Forget { inner, hash };
    let _one_at_a_time = lock.lock().await;
    if cached(&done, &hash, size).await? {
        return Ok(done);
    }
    let _permit = inner.downloads.acquire().await.map_err(|_| BlobError::Link(LinkError::Stopped))?;
    let part = partial.join(format!("{name}.part"));
    let conn = inner.connection(from, wire::ALPN_BLOBS).await?;
    // A connection just made may become direct a moment later (hole punching): wait a little for it.
    if direct_path(&conn).is_none() {
        let mut paths = conn.paths_stream();
        if !matches!(tokio::time::timeout(Duration::from_secs(3), paths.wait_any(|p| p.is_ip())).await, Ok(Some(_))) {
            return Err(BlobError::NotDirect);
        }
    }
    let mut restarted = false;
    loop {
        let p = part.clone();
        let offset = blocking(move || Ok(store::partial_len(&p))).await?;
        match receive(inner, &conn, &hash, &part, offset, size).await {
            Err(BlobError::Protocol(p)) if p == "offset" && !restarted => {
                restarted = true;
                let _ = tokio::fs::remove_file(&part).await;
            }
            Err(e) => return Err(e),
            Ok(()) => break,
        }
    }
    let check = part.clone();
    // A partial unlinked while its file was open can still receive every byte. Only that
    // missing file is resumable. Wrong bytes and other disk errors stay terminal.
    let actual = blocking(move || match store::hash_file(&check) {
        Ok(hash) => Ok(Some(hash)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }).await?.ok_or(BlobError::Interrupted)?;
    if actual != hash {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(BlobError::Corrupt);
    }
    let (p, d) = (part.clone(), done.clone());
    blocking(move || store::publish(&p, &d, &hash)).await?;
    Ok(done)
}

/// Whether the blob is here already, whole: a file whose bytes are not its name's hash (damaged, replaced, a link)
/// is removed (the link itself, never what it points to) and fetched again.
async fn cached(done: &Path, hash: &[u8; 32], size: Size) -> Result<bool, BlobError> {
    let (d, h) = (done.to_path_buf(), *hash);
    blocking(move || {
        let Ok(meta) = std::fs::symlink_metadata(&d) else { return Ok(false) };
        if size.fits(meta.len()) && store::valid(&d, &h) {
            return Ok(true);
        }
        std::fs::remove_file(&d)?;
        Ok(false)
    })
    .await
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> std::io::Result<T> + Send + 'static) -> Result<T, BlobError> {
    tokio::task::spawn_blocking(f).await.map_err(|e| BlobError::Io(e.to_string()))?.map_err(|e| BlobError::Io(e.to_string()))
}

/// Disk space promised to a download under way (review 1130, S05): two downloads never count the same free bytes.
struct Reservation<'a> {
    inner: &'a Inner,
    bytes: u64,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        let mut r = locked(&self.inner.reserved);
        *r = r.saturating_sub(self.bytes);
    }
}

fn reserve(inner: &Inner, needed: u64) -> Result<Reservation<'_>, BlobError> {
    let mut reserved = locked(&inner.reserved);
    if (inner.free_space)(&inner.blob_dir).is_some_and(|free| free < reserved.saturating_add(needed).saturating_add(DISK_MARGIN)) {
        return Err(BlobError::NoSpace { needed });
    }
    *reserved += needed;
    Ok(Reservation { inner, bytes: needed })
}

/// Takes a finished fetch's lock out of the map when nobody else waits on it.
struct Forget<'a> {
    inner: &'a Arc<Inner>,
    hash: [u8; 32],
}

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        let mut map = locked(&self.inner.fetching);
        // Ours and the map's: nobody else holds it.
        if map.get(&self.hash).is_some_and(|l| Arc::strong_count(l) <= 2) {
            map.remove(&self.hash);
        }
    }
}

async fn receive(inner: &Arc<Inner>, conn: &Connection, hash: &[u8; 32], part: &Path, offset: u64, expect: Size) -> Result<(), BlobError> {
    let (mut send, mut recv) = conn.open_bi().await.map_err(interrupted)?;
    // The request (a picture's hash) goes on the direct path too (review N02).
    let direct = direct_path(conn).ok_or(BlobError::NotDirect)?;
    let _kept = on_direct(conn, &send, direct, inner.limits.direct_path_grace).ok_or(BlobError::NotDirect)?;
    send.write_all(&wire::blob_request(hash, offset)).await.map_err(interrupted)?;
    let _ = send.finish();
    let mut head = [0u8; BLOB_REPLY];
    match tokio::time::timeout(inner.limits.call_timeout, recv.read_exact(&mut head)).await {
        Ok(Ok(())) => {}
        Ok(Err(_)) => return Err(BlobError::Interrupted),
        Err(_) => return Err(BlobError::Link(LinkError::Timeout)),
    }
    if head[0] != VERSION {
        return Err(BlobError::Protocol(format!("version {}", head[0])));
    }
    let size = u64::from_be_bytes(head[2..10].try_into().unwrap_or([0; 8]));
    match BlobStatus::from_u8(head[1]) {
        Some(BlobStatus::Ok) => {}
        Some(BlobStatus::NotDirect) => return Err(BlobError::NotDirect),
        Some(BlobStatus::NotFound) => return Err(BlobError::NotFound),
        Some(BlobStatus::Busy) => return Err(BlobError::Busy),
        Some(BlobStatus::NotApproved) => return Err(BlobError::Link(LinkError::NotApproved)),
        Some(BlobStatus::BadOffset) => return Err(BlobError::Protocol("offset".into())),
        Some(BlobStatus::Version) | None => return Err(BlobError::Protocol(format!("status {}", head[1]))),
    }
    if size > inner.limits.max_blob || !expect.fits(size) {
        let _ = recv.stop(VarInt::from_u32(0));
        return Err(BlobError::TooLarge);
    }
    let needed = size.saturating_sub(offset);
    let _reserved = match reserve(inner, needed) {
        Ok(r) => r,
        Err(e) => {
            let _ = recv.stop(VarInt::from_u32(0));
            return Err(e);
        }
    };
    let p = part.to_path_buf();
    // A cancelled write can finish between measuring the partial and opening it.
    let file = blocking(move || {
        let file = store::open_part(&p)?;
        Ok((file.metadata()?.len() == offset).then_some(file))
    }).await?.ok_or(BlobError::Interrupted)?;
    let mut file = tokio::fs::File::from_std(file);
    let mut have = offset;
    let mut buf = vec![0u8; 64 * 1024];
    while have < size {
        let read = tokio::time::timeout(Duration::from_secs(30), recv.read(&mut buf)).await;
        let n = match read {
            Ok(Ok(Some(n))) => n,
            Ok(Ok(None)) | Ok(Err(_)) | Err(_) => {
                let _ = file.flush().await;
                return Err(BlobError::Interrupted);
            }
        };
        if have + n as u64 > size {
            let _ = recv.stop(VarInt::from_u32(0));
            return Err(BlobError::Protocol("more bytes than announced".into()));
        }
        file.write_all(&buf[..n]).await.map_err(|e| BlobError::Io(e.to_string()))?;
        have += n as u64;
        inner.counters.blob_bytes_received.fetch_add(n as u64, Ordering::Relaxed);
    }
    file.flush().await.map_err(|e| BlobError::Io(e.to_string()))?;
    file.sync_all().await.map_err(|e| BlobError::Io(e.to_string()))?;
    Ok(())
}

fn interrupted<E>(_: E) -> BlobError {
    BlobError::Interrupted
}

/// What a blob of these bytes is asked for by.
pub fn hash_of(bytes: &[u8]) -> [u8; 32] {
    *blake3::hash(bytes).as_bytes()
}

pub(crate) fn hash_file(path: &Path) -> std::io::Result<[u8; 32]> {
    store::hash_file(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bucket_holds_the_rate() {
        let mut b = Bucket::new(1_000_000);
        assert_eq!(b.take(1_000_000), Duration::ZERO);
        let wait = b.take(500_000);
        assert!(wait > Duration::from_millis(400) && wait <= Duration::from_millis(501), "{wait:?}");
    }

    #[test]
    fn a_name_is_the_hash_in_hex_and_nothing_else() {
        assert_eq!(hex(&[0xab; 32]), "ab".repeat(32));
    }
}
