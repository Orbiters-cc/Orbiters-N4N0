//! `orbiters/rpc/1`: a request is a bidirectional stream (one request frame, one reply frame); an event is a
//! unidirectional stream (one frame, no reply). Frames and kinds: [`crate::wire`]. Each stream is bounded by its kind's
//! limits and by the connection's stream limit ([`crate::Limits::streams_per_connection`]).

use crate::admission::NOT_APPROVED;
use crate::wire::{self, Kind, Status, RPC_HEAD, VERSION};
use crate::{blobs, DeviceId, Inner, LinkError, Refusal, Reply};
use bytes::Bytes;
use iroh::endpoint::{Connection, RecvStream, SendStream, VarInt, WriteError};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};

/// The body of a `Failed` reply to a direct-only kind asked on a connection with no direct path: nothing was done with it.
pub(crate) const NOT_DIRECT: &[u8] = b"not direct";
/// The same once it was handled and only its reply has no direct path left: the caller must not take it for one that never came.
const REPLY_NOT_DIRECT: &[u8] = b"handled, its reply not direct";

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;
pub type RequestHandler = Arc<dyn Fn(DeviceId, Bytes) -> BoxFuture<Result<Bytes, String>> + Send + Sync>;
pub type EventHandler = Arc<dyn Fn(DeviceId, Bytes) -> BoxFuture<()> + Send + Sync>;

/// What this device answers. [`wire::PING`] and [`wire::HELLO`] are answered by the link itself.
#[derive(Clone, Default)]
pub struct Handlers {
    requests: HashMap<u16, RequestHandler>,
    events: HashMap<u16, EventHandler>,
    /// Asked right before a reply of that kind is written to the wire: `false`, and only "not ready" is written (stream P's
    /// authorization: a reply prepared while serving was allowed is not sent once it no longer is).
    guards: HashMap<u16, Arc<dyn Fn() -> bool + Send + Sync>>,
}

impl Handlers {
    pub fn new() -> Handlers {
        Handlers::default()
    }

    /// Answers requests of `kind` (a kind of [`wire::KINDS`]).
    pub fn on_request<F, Fut>(mut self, kind: Kind, f: F) -> Handlers
    where
        F: Fn(DeviceId, Bytes) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Bytes, String>> + Send + 'static,
    {
        self.requests.insert(kind.id, Arc::new(move |from, body| Box::pin(f(from, body))));
        self
    }

    /// Guards the replies of `kind` (see the field).
    pub fn guard<F: Fn() -> bool + Send + Sync + 'static>(mut self, kind: Kind, f: F) -> Handlers {
        self.guards.insert(kind.id, Arc::new(f));
        self
    }

    /// Receives events of `kind`.
    pub fn on_event<F, Fut>(mut self, kind: Kind, f: F) -> Handlers
    where
        F: Fn(DeviceId, Bytes) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.events.insert(kind.id, Arc::new(move |from, body| Box::pin(f(from, body))));
        self
    }

    fn handled(&self) -> Vec<u16> {
        let mut k: Vec<u16> = [wire::PING.id, wire::HELLO.id, wire::DIAL.id].into_iter().chain(self.requests.keys().copied()).chain(self.events.keys().copied()).collect();
        k.sort();
        k.dedup();
        k
    }
}

/// Serves what the peer opens on `conn` until it closes.
pub(crate) async fn serve(inner: Weak<Inner>, conn: Connection, alpn: &'static [u8]) {
    let rpc = alpn == wire::ALPN_RPC;
    loop {
        tokio::select! {
            bi = conn.accept_bi() => {
                let Ok((send, recv)) = bi else { break };
                let Some(i) = inner.upgrade() else { break };
                if rpc {
                    tokio::spawn(answer(i, conn.clone(), send, recv));
                } else {
                    tokio::spawn(blobs::serve(i, conn.clone(), send, recv));
                }
            }
            uni = conn.accept_uni(), if rpc => {
                let Ok(recv) = uni else { break };
                let Some(i) = inner.upgrade() else { break };
                tokio::spawn(event(i, conn.clone(), recv));
            }
        }
    }
}

/// An answer of this many bytes is somebody copying something, and another one follows it within this long while they do.
const LARGE: usize = 64 << 10;
pub(crate) const ONE_AFTER_ANOTHER: std::time::Duration = std::time::Duration::from_secs(2);

/// Writes a reply, within the stall deadline: a device that stops reading does not hold the stream.
async fn reply(inner: &Inner, mut send: SendStream, status: Status, body: &[u8]) {
    let head = wire::rpc_reply_head(status, body.len() as u32);
    let write = async {
        send.write_all(&head).await.ok()?;
        send.write_all(body).await.ok()?;
        send.finish().ok()
    };
    if tokio::time::timeout(inner.limits.stall_timeout, write).await.is_err() {
        let _ = send.reset(VarInt::from_u32(3));
    }
}

fn refuse_removed(inner: &Inner, conn: &Connection) {
    inner.counters.requests_refused.fetch_add(1, Ordering::Relaxed);
    conn.close(NOT_APPROVED, b"not approved");
}

async fn answer(inner: Arc<Inner>, conn: Connection, send: SendStream, mut recv: RecvStream) {
    let peer = conn.remote_id();
    let mut head = [0u8; RPC_HEAD];
    let read_head = tokio::time::timeout(inner.limits.call_timeout, recv.read_exact(&mut head)).await;
    if !matches!(read_head, Ok(Ok(()))) {
        return;
    }
    let (version, kind, len) = wire::parse_head(&head);
    if version != VERSION {
        let _ = recv.stop(VarInt::from_u32(0));
        return reply(&inner, send, Status::Version, &[]).await;
    }
    let _admitted = match inner.admit(peer) {
        Ok(a) => a,
        Err(Refusal::NotApproved) => {
            let _ = recv.stop(VarInt::from_u32(0));
            reply(&inner, send, Status::NotApproved, &[]).await;
            conn.close(NOT_APPROVED, b"not approved");
            return;
        }
        Err(Refusal::Busy) => {
            let _ = recv.stop(VarInt::from_u32(0));
            return reply(&inner, send, Status::Busy, &[]).await;
        }
    };
    let handler = inner.handlers.requests.get(&kind).cloned();
    let Some(spec) = wire::kind(kind).filter(|_| handler.is_some() || kind == wire::PING.id || kind == wire::HELLO.id || kind == wire::DIAL.id) else {
        // A kind unknown here, or known and not handled: ignored, the body unread.
        let _ = recv.stop(VarInt::from_u32(0));
        return reply(&inner, send, Status::Unknown, &[]).await;
    };
    if len > spec.max_request {
        let _ = recv.stop(VarInt::from_u32(0));
        return reply(&inner, send, Status::TooLarge, &[]).await;
    }
    // Personal content (stream P's index): only on a direct path, the reply bound to it before its first byte.
    let direct = if spec.direct_only {
        match blobs::direct_path(&conn) {
            Some(path) => Some(path),
            None => {
                let _ = recv.stop(VarInt::from_u32(0));
                return reply(&inner, send, Status::Failed, NOT_DIRECT).await;
            }
        }
    } else {
        None
    };
    let mut body = vec![0u8; len as usize];
    if !matches!(tokio::time::timeout(inner.limits.call_timeout, recv.read_exact(&mut body)).await, Ok(Ok(()))) {
        return;
    }
    // Removed while its body arrived: not dispatched (review 1130, B13).
    if !inner.approved(&peer) {
        return refuse_removed(&inner, &conn);
    }
    inner.counters.requests_served.fetch_add(1, Ordering::Relaxed);
    let answer = if kind == wire::PING.id {
        Ok(Bytes::new())
    } else if kind == wire::DIAL.id {
        // The other device needs a connection on another protocol and cannot dial this one (it only calls out... or this
        // one does): this one dials it. Only an approved device can ask, within its request budget.
        match body.first().copied().and_then(wire::alpn_of) {
            Some(alpn) => {
                let me = inner.clone();
                tokio::spawn(async move {
                    let _ = me.connection(peer, alpn).await;
                });
                Ok(Bytes::new())
            }
            None => Err("unknown protocol".into()),
        }
    } else if kind == wire::HELLO.id {
        let hello = wire::Hello { kinds: inner.handlers.handled(), app: inner.app_version.clone(), serves_blobs: true };
        Ok(Bytes::from(postcard::to_stdvec(&hello).unwrap_or_default()))
    } else if let Some(h) = handler {
        h(peer, Bytes::from(body)).await
    } else {
        Err(String::new())
    };
    // Removed while it was handled: the answer (a session, an index) is not given.
    if !inner.approved(&peer) {
        return refuse_removed(&inner, &conn);
    }
    // Its reply takes a direct path, and another when that one closes; with none left, nothing personal is written.
    if direct.is_some() {
        let kept = blobs::direct_path(&conn).filter(|_| !inner.no_way_back.load(Ordering::SeqCst));
        let kept = kept.and_then(|path| blobs::on_direct(&conn, &send, path, inner.limits.direct_path_grace));
        let Some(kept) = kept else { return reply(&inner, send, Status::Failed, REPLY_NOT_DIRECT).await };
        // Until the other device has all of it (this returns before: its place among the requests is free again).
        let (sent, most) = (send.clone(), inner.limits.call_timeout);
        tokio::spawn(async move {
            let _ = tokio::time::timeout(most, sent.stopped()).await;
            drop(kept);
        });
    }
    // The guard of its kind, at the moment the reply is written.
    if answer.is_ok() && inner.handlers.guards.get(&kind).is_some_and(|g| !g()) {
        return reply(&inner, send, Status::Failed, b"not ready").await;
    }
    match answer {
        Ok(b) if b.len() as u64 <= spec.max_reply as u64 => {
            if b.len() >= LARGE {
                crate::locked(&inner.large).insert(kind, std::time::Instant::now());
            }
            reply(&inner, send, Status::Ok, &b).await
        }
        Ok(_) => reply(&inner, send, Status::Failed, b"reply too large").await,
        Err(why) => {
            let why = &why.as_bytes()[..why.len().min(200)];
            reply(&inner, send, Status::Failed, why).await
        }
    }
}

async fn event(inner: Arc<Inner>, conn: Connection, mut recv: RecvStream) {
    let peer = conn.remote_id();
    let mut head = [0u8; RPC_HEAD];
    if !matches!(tokio::time::timeout(inner.limits.call_timeout, recv.read_exact(&mut head)).await, Ok(Ok(()))) {
        return;
    }
    let (version, kind, len) = wire::parse_head(&head);
    let handler = inner.handlers.events.get(&kind).cloned();
    let fits = wire::kind(kind).is_some_and(|k| len <= k.max_request);
    let (Some(handler), true, VERSION) = (handler, fits, version) else {
        let _ = recv.stop(VarInt::from_u32(0));
        return; // ignored: an unknown kind, too large, another version
    };
    let _admitted = match inner.admit(peer) {
        Ok(a) => a,
        Err(Refusal::NotApproved) => return refuse_removed(&inner, &conn),
        Err(Refusal::Busy) => {
            let _ = recv.stop(VarInt::from_u32(0));
            return; // dropped: over its budget
        }
    };
    let mut body = vec![0u8; len as usize];
    if matches!(tokio::time::timeout(inner.limits.call_timeout, recv.read_exact(&mut body)).await, Ok(Ok(()))) {
        if !inner.approved(&peer) {
            return refuse_removed(&inner, &conn);
        }
        inner.counters.requests_served.fetch_add(1, Ordering::Relaxed);
        handler(peer, Bytes::from(body)).await;
    }
}

fn closed(e: impl std::fmt::Display) -> LinkError {
    LinkError::Closed(e.to_string())
}

/// `still`: asked with the way there and a stream on it, right before the first byte is written.
pub(crate) async fn call<S: Fn() -> bool + ?Sized>(inner: &Arc<Inner>, to: DeviceId, kind: Kind, body: &[u8], still: &S) -> Result<Reply, LinkError> {
    if body.len() as u64 > kind.max_request as u64 {
        return Err(LinkError::TooLarge);
    }
    let mut retried = false;
    loop {
        let conn = inner.connection(to, wire::ALPN_RPC).await?;
        // A direct-only kind: a connection just made may become direct a moment later; otherwise nothing is sent.
        let direct = if kind.direct_only { Some(direct_path_soon(&conn).await.ok_or(LinkError::NotDirect)?) } else { None };
        let opened = conn.open_bi().await;
        let (mut send, mut recv) = match opened {
            Ok(s) => s,
            // A connection that died since it was last used: one new dial.
            Err(_) if !retried => {
                retried = true;
                conn.close(VarInt::from_u32(0), b"");
                continue;
            }
            Err(e) => return Err(closed(e)),
        };
        let _kept = match direct {
            Some(path) => Some(blobs::on_direct(&conn, &send, path, inner.limits.direct_path_grace).ok_or(LinkError::NotDirect)?),
            None => None,
        };
        if !still() {
            let _ = send.reset(VarInt::from_u32(0));
            return Err(LinkError::CalledOff);
        }
        let exchange = async {
            // The other side can answer before it has read it all, and then reads no more: a request it does not know, one too many, one it
            // refuses. Its answer is there to read; an end of the writing alone was taken for a lost device, "offline" for "older".
            let write = async {
                send.write_all(&wire::rpc_request_head(kind.id, body.len() as u32)).await?;
                send.write_all(body).await
            };
            match write.await {
                Ok(()) => send.finish().map_err(closed)?,
                Err(WriteError::Stopped(_)) => {}
                Err(e) => return Err(closed(e)),
            }
            let mut head = [0u8; RPC_HEAD];
            recv.read_exact(&mut head).await.map_err(closed)?;
            let (version, word, len) = wire::parse_head(&head);
            if version != VERSION {
                return Ok(Reply::Version(version));
            }
            let status = Status::from_u8((word >> 8) as u8).ok_or_else(|| LinkError::Protocol("unknown status".into()))?;
            if len > kind.max_reply.max(256) {
                return Err(LinkError::Protocol("reply larger than its kind allows".into()));
            }
            let mut reply = vec![0u8; len as usize];
            recv.read_exact(&mut reply).await.map_err(closed)?;
            Ok(match status {
                Status::Ok => Reply::Ok(Bytes::from(reply)),
                Status::Unknown => Reply::Ignored,
                Status::Busy => Reply::Busy,
                Status::Failed if kind.direct_only && reply == NOT_DIRECT => return Err(LinkError::NotDirect),
                Status::Failed => Reply::Failed(String::from_utf8_lossy(&reply).into_owned()),
                Status::Version => Reply::Version(version),
                Status::NotApproved => Reply::NotApproved,
                Status::TooLarge => return Err(LinkError::TooLarge),
            })
        };
        let result = tokio::time::timeout(inner.limits.call_timeout, exchange).await.map_err(|_| LinkError::Timeout)?;
        // The connection lost to another one to the same device (both dialled at once): once more, on the one kept.
        // Only a request that does the same asked twice (a read): another could be done twice when only its reply was lost.
        if kind.idempotent && result.is_err() && !retried && conn.close_reason().is_some() && inner.open_connection(&(to, wire::ALPN_RPC)).is_some() {
            retried = true;
            continue;
        }
        return result;
    }
}

/// The connection's direct path, waiting up to 3 s for one (hole punching in progress), as a blob fetch does.
async fn direct_path_soon(conn: &Connection) -> Option<noq::PathId> {
    if let Some(p) = blobs::direct_path(conn) {
        return Some(p);
    }
    let mut paths = conn.paths_stream();
    match tokio::time::timeout(std::time::Duration::from_secs(3), paths.wait_any(|p| p.is_ip())).await {
        Ok(Some(p)) => Some(p.id()),
        _ => None,
    }
}

/// One request on a given connection (the link's own: `dial`), its reply's status only.
pub(crate) async fn ask_on(inner: &Arc<Inner>, conn: &Connection, kind: Kind, body: &[u8]) -> Result<(), LinkError> {
    let exchange = async {
        let (mut send, mut recv) = conn.open_bi().await.map_err(closed)?;
        send.write_all(&wire::rpc_request_head(kind.id, body.len() as u32)).await.map_err(closed)?;
        send.write_all(body).await.map_err(closed)?;
        send.finish().map_err(closed)?;
        let mut head = [0u8; RPC_HEAD];
        recv.read_exact(&mut head).await.map_err(closed)?;
        let (_, word, _) = wire::parse_head(&head);
        match Status::from_u8((word >> 8) as u8) {
            Some(Status::Ok) => Ok(()),
            _ => Err(LinkError::Protocol("refused".into())),
        }
    };
    tokio::time::timeout(inner.limits.call_timeout, exchange).await.map_err(|_| LinkError::Timeout)?
}

pub(crate) async fn notify(inner: &Arc<Inner>, to: DeviceId, kind: Kind, body: &[u8]) -> Result<(), LinkError> {
    if body.len() as u64 > kind.max_request as u64 {
        return Err(LinkError::TooLarge);
    }
    // Personal content goes by request and reply only, bound to a direct path (review N02): never as an event.
    if kind.direct_only {
        return Err(LinkError::NotDirect);
    }
    let conn = inner.connection(to, wire::ALPN_RPC).await?;
    let send = async {
        let mut send = conn.open_uni().await.map_err(closed)?;
        send.write_all(&wire::rpc_request_head(kind.id, body.len() as u32)).await.map_err(closed)?;
        send.write_all(body).await.map_err(closed)?;
        send.finish().map_err(closed)
    };
    tokio::time::timeout(inner.limits.call_timeout, send).await.map_err(|_| LinkError::Timeout)?
}
