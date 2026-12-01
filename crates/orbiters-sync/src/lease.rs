//! Leases (DESIGN-V2 A37, stream S's request): one device of the member holds something for a while — the event host of a
//! VRChat account, say. A lease is an item (its kind and source the caller's, encrypted like every item) whose record names
//! its holder; it lives by the SERVER's clock (its life given from the server's time as this device estimates it, A16).
//!
//! Every change is ONE compare-and-set on the version this device just read ([`Engine::put_if`]), and every call reads the
//! mailbox first: a claim, a renewal or a goodbye is never written over a version it did not see — a claim retried after a
//! conflict or a lost answer re-reads, and finds the new holder (or itself); a goodbye of a former holder finds the lease
//! is no longer its own and writes nothing. No device clock is compared with another's.
//!
//! A lease can be taken when nobody holds it: never written, a goodbye, or lapsed (its life over by the server's clock, with
//! [`GRACE_MS`] of margin for this device's estimate). It is renewed and given up only by its holder.

use crate::engine::Engine;
use crate::ids::DeviceId;
use crate::server::{Fail, Server};
use serde_json::json;

/// Margin on this device's estimate of the server's time before a lease another device held counts as lapsed.
pub const GRACE_MS: u64 = 5_000;

/// What this device knows of a lease after reading it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaseView {
    /// Who holds it (the device that wrote the version held, naming itself): none when nobody does.
    pub holder: Option<DeviceId>,
    /// When its life ends, by the server's clock (Unix ms).
    pub expires_at: u64,
    /// The compare-and-set version read (what the next change is conditioned on).
    pub version: u64,
    /// This device holds it, and its life is not over.
    pub mine: bool,
}

/// How a claim, a renewal or a goodbye ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Done: this device holds it (a claim, a renewal), or gave it up (a goodbye).
    Done(LeaseView),
    /// Another device holds it: nothing was written.
    Held(LeaseView),
    /// It changed between the read and the write: nothing was written; call again (it reads again).
    Lost,
}

/// The lease `kind`/`source` as held here now (no request).
pub fn observe(engine: &Engine, kind: &str, source: &str, now: u64) -> LeaseView {
    let t = engine.time(now);
    let me = engine.id();
    let (version, holder, expires_at) = match engine.slot(kind, source) {
        Some(slot) => {
            let named = slot.record.as_ref().filter(|r| !r.deleted).and_then(|r| r.body["holder"].as_str()).and_then(|h| h.parse::<DeviceId>().ok());
            // A holder is only the device that wrote that version naming itself; it holds while the life lasts.
            let holder = named.filter(|h| slot.writer == Some(*h) && slot.expires_at > t);
            (slot.version, holder, slot.expires_at)
        }
        None => (0, None, 0),
    };
    LeaseView { holder, expires_at, version, mine: holder == Some(me) }
}

/// Whether nobody holds it, for a claim: no holder, or a holder whose life is over by more than the margin.
fn free(engine: &Engine, kind: &str, source: &str, now: u64) -> bool {
    let t = engine.time(now);
    match engine.slot(kind, source) {
        Some(slot) => {
            let held = slot.record.as_ref().is_some_and(|r| !r.deleted && r.body["holder"].is_string());
            !held || slot.expires_at.saturating_add(GRACE_MS) <= t
        }
        None => true,
    }
}

/// Takes the lease for `ttl_ms` when nobody holds it (or this device does). Reads first.
pub fn claim(engine: &mut Engine, srv: &mut dyn Server, kind: &str, source: &str, ttl_ms: u64, now: u64) -> Result<Outcome, Fail> {
    engine.sync(srv, now)?;
    let view = observe(engine, kind, source, now);
    if !view.mine && !free(engine, kind, source, now) {
        return Ok(Outcome::Held(view));
    }
    write(engine, srv, kind, source, false, ttl_ms, view.version, now)
}

/// Extends this device's lease by `ttl_ms` from now. Reads first; another holder: nothing written.
pub fn renew(engine: &mut Engine, srv: &mut dyn Server, kind: &str, source: &str, ttl_ms: u64, now: u64) -> Result<Outcome, Fail> {
    engine.sync(srv, now)?;
    let view = observe(engine, kind, source, now);
    if !view.mine {
        return Ok(Outcome::Held(view));
    }
    write(engine, srv, kind, source, false, ttl_ms, view.version, now)
}

/// Gives this device's lease up (a goodbye). Reads first; when it is no longer this device's, nothing is written — a former
/// holder never evicts the current one.
pub fn release(engine: &mut Engine, srv: &mut dyn Server, kind: &str, source: &str, ttl_ms: u64, now: u64) -> Result<Outcome, Fail> {
    engine.sync(srv, now)?;
    let view = observe(engine, kind, source, now);
    if !view.mine {
        return Ok(Outcome::Held(view));
    }
    write(engine, srv, kind, source, true, ttl_ms, view.version, now)
}

#[allow(clippy::too_many_arguments)]
fn write(engine: &mut Engine, srv: &mut dyn Server, kind: &str, source: &str, goodbye: bool, ttl_ms: u64, version: u64, now: u64) -> Result<Outcome, Fail> {
    let me = engine.id().to_string();
    let body = if goodbye { json!({ "gone": me }) } else { json!({ "holder": me }) };
    if engine.put_if(srv, kind, source, body, goodbye, ttl_ms, version, now)? {
        Ok(Outcome::Done(observe(engine, kind, source, now)))
    } else {
        Ok(Outcome::Lost)
    }
}
