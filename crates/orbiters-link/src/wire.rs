//! Everything that goes on the wire, in one place: the ALPNs, every RPC message kind with its size limits, the frames of
//! both protocols and the addressing record published through the mailbox. Integers are big-endian; bodies are postcard
//! (a stable, compact serde format: postcard 1.x's wire format is frozen). Every frame starts with a protocol version
//! byte; a peer that speaks a newer version is answered [`Status::Version`], never dropped silently.

use serde::{Deserialize, Serialize};
use std::net::SocketAddr;

/// Small requests, replies and one-way events between two devices of one member.
pub const ALPN_RPC: &[u8] = b"orbiters/rpc/1";
/// Pictures, 3D pictures and thumbnails, content-addressed: only ever on a direct path (LINK.md, "Blobs").
pub const ALPN_BLOBS: &[u8] = b"orbiters/blobs/1";

/// The version of both protocols' frames.
pub const VERSION: u8 = 1;

/// One RPC message kind: its number on the wire, a name for logs, and the largest request and reply it may carry. A
/// request or reply over its limit is refused before it is read whole ([`Status::TooLarge`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kind {
    pub id: u16,
    pub name: &'static str,
    pub max_request: u32,
    pub max_reply: u32,
    /// Which stream of the programme owns its body format (SPEC.md).
    pub owner: &'static str,
    /// Asking twice does what asking once does (a read): a request lost with a connection that lost to another is asked
    /// again. Any other kind is never repeated by the link (VERIFY-F-L, "Link").
    pub idempotent: bool,
    /// Personal content (a picture index: file names, worlds, people): asked and answered only on a connection with a direct
    /// path, and the reply is bound to that path before its first byte, as blobs are (stream P: "never through a relay").
    pub direct_only: bool,
}

/// Liveness and round-trip time: an empty body each way.
pub const PING: Kind = Kind { id: 0x0001, name: "ping", max_request: 64, max_reply: 64, owner: "L", idempotent: true, direct_only: false };
/// What each side speaks: [`Hello`] both ways, asked once per connection by whoever needs it.
pub const HELLO: Kind = Kind { id: 0x0002, name: "hello", max_request: 1024, max_reply: 1024, owner: "L", idempotent: true, direct_only: false };
/// "Call me back on this protocol" (body: one byte, [`ALPN_CODE_RPC`] or [`ALPN_CODE_BLOBS`]): asked of a device that can only
/// call out, over the connection it opened, when another protocol is needed (its firewall would refuse that dial).
pub const DIAL: Kind = Kind { id: 0x0003, name: "dial", max_request: 8, max_reply: 8, owner: "L", idempotent: true, direct_only: false };
pub const ALPN_CODE_RPC: u8 = 1;
pub const ALPN_CODE_BLOBS: u8 = 2;

pub fn alpn_code(alpn: &[u8]) -> u8 {
    if alpn == ALPN_BLOBS {
        ALPN_CODE_BLOBS
    } else {
        ALPN_CODE_RPC
    }
}

pub fn alpn_of(code: u8) -> Option<&'static [u8]> {
    match code {
        ALPN_CODE_RPC => Some(ALPN_RPC),
        ALPN_CODE_BLOBS => Some(ALPN_BLOBS),
        _ => None,
    }
}

/// Reserved for stream S: a device without a VRChat session asks for one (never stored, never in the mailbox).
pub const SESSION_ASK: Kind = Kind { id: 0x0100, name: "vrchat.session.ask", max_request: 2048, max_reply: 8192, owner: "S", idempotent: false, direct_only: false };
/// Stream S (round 3): the session itself, sealed to the asking device, sent by the giving device right after its last check,
/// inside the section every revocation takes (the answer to `vrchat.session.ask` never carries it). Direct paths only (round 4):
/// a request whose body is bound to a direct path before its first byte; its reply is a small acknowledgement.
pub const SESSION_GIVE: Kind = Kind { id: 0x0103, name: "vrchat.session.give", max_request: 8192, max_reply: 64, owner: "S", idempotent: false, direct_only: true };
/// Batch 1239: what became of a session given (`vrchat.session.give`), told back by the device that got it: taken, or why
/// not. Never anything of the session. A device from before it answers Unknown and goes on as it did.
pub const SESSION_RESULT: Kind = Kind { id: 0x0104, name: "vrchat.session.result", max_request: 512, max_reply: 64, owner: "S", idempotent: true, direct_only: true };
/// Batch 1239: a request to VRChat of a device with no session, made by the one that has it (its words:
/// `orbiters_core::vrchat_api::through::carry`). Never asked twice by the link: an action is done once. Direct paths only.
pub const VRCHAT_THROUGH: Kind = Kind { id: 0x0105, name: "vrchat.through", max_request: 64 * 1024, max_reply: 1024 * 1024, owner: "S", idempotent: false, direct_only: true };
/// Reserved for stream S: the event host forwards VRChat's pipeline events (one-way).
pub const HOST_EVENTS: Kind = Kind { id: 0x0101, name: "vrchat.host.events", max_request: 64 * 1024, max_reply: 256, owner: "S", idempotent: false, direct_only: false };
/// Reserved for stream S: the shared rate budget (a device asks the host for a slot).
pub const RATE_SLOT: Kind = Kind { id: 0x0102, name: "vrchat.rate.slot", max_request: 256, max_reply: 256, owner: "S", idempotent: false, direct_only: false };
/// Stream P: a page of a device's picture index (no picture bytes: those are blobs). Its body format is
/// `orbiters-pictures`' (`wire::IndexAsk` / `IndexPage`). Direct paths only: file names, worlds and people are personal.
pub const PICTURE_INDEX: Kind = Kind { id: 0x0200, name: "pictures.index", max_request: 1024, max_reply: 512 * 1024, owner: "P", idempotent: true, direct_only: true };
/// Stream P: "have these ready" — thumbnails and 3D captures' file lists made by the holder, answered with their hashes
/// (or "not yet"); the bytes then travel as blobs. Direct paths only.
pub const PICTURE_PREPARE: Kind = Kind { id: 0x0201, name: "pictures.prepare", max_request: 4096, max_reply: 8192, owner: "P", idempotent: true, direct_only: true };

/// Paged history changes. Neither request nor reply may use a relay.
pub const HISTORY: Kind = Kind { id: 0x0300, name: "history.changes", max_request: 1024, max_reply: 512 * 1024, owner: "history", idempotent: true, direct_only: true };

/// Paged project catalogue, revision manifests and verified file ranges. No mailbox hints.
pub const PROJECTS: Kind = Kind { id: 0x0400, name: "projects.read", max_request: 4096, max_reply: 1024 * 1024, owner: "projects", idempotent: true, direct_only: true };

/// The sharp picture of one project in that catalogue, asked for while its card is on screen.
pub const PROJECT_PICTURE: Kind = Kind { id: 0x0401, name: "projects.picture", max_request: 256, max_reply: 300 * 1024, owner: "projects", idempotent: true, direct_only: true };

/// Reconstruction offers, status and bounded, job-scoped file ranges.
pub const RECONSTRUCT: Kind = Kind { id: 0x0500, name: "capture.reconstruct", max_request: 4096, max_reply: 1024 * 1024, owner: "capture", idempotent: false, direct_only: true };

/// The avatar worn, packed for Home: what a computer has of one, and bounded ranges of it (`orbiters-avatar-link`).
pub const AVATAR: Kind = Kind { id: 0x0600, name: "avatar.read", max_request: 4096, max_reply: 1024 * 1024, owner: "avatar", idempotent: true, direct_only: true };

/// Friends in common with the VRChat account in use, read by one of the member's computers for all of them (`orbiters-records`, `friends`).
pub const FRIENDS: Kind = Kind { id: 0x0700, name: "friends.common", max_request: 64 * 1024, max_reply: 1024 * 1024, owner: "friends", idempotent: true, direct_only: true };

/// Every kind there is. A kind received that is not here is answered [`Status::Unknown`] (a request) or dropped (an
/// event): never an error, so that a newer device can talk to an older one.
pub const KINDS: &[Kind] = &[PING, HELLO, DIAL, SESSION_ASK, HOST_EVENTS, RATE_SLOT, SESSION_GIVE, SESSION_RESULT, VRCHAT_THROUGH, PICTURE_INDEX, PICTURE_PREPARE, HISTORY, PROJECTS, PROJECT_PICTURE, RECONSTRUCT, AVATAR, FRIENDS];

pub fn kind(id: u16) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.id == id)
}

/// How a request was answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Status {
    Ok = 0,
    /// The kind is not known here, or nobody here handles it: ignored, as the spec asks.
    Unknown = 1,
    TooLarge = 2,
    /// The handler failed; the body may say why (a short text, never a secret).
    Failed = 3,
    Busy = 4,
    /// The frame's version is not spoken here; the reply's version byte is the one spoken.
    Version = 5,
    /// The asking device is not (or no longer) an approved device of the member.
    NotApproved = 6,
}

impl Status {
    pub fn from_u8(b: u8) -> Option<Status> {
        Some(match b {
            0 => Status::Ok,
            1 => Status::Unknown,
            2 => Status::TooLarge,
            3 => Status::Failed,
            4 => Status::Busy,
            5 => Status::Version,
            6 => Status::NotApproved,
            _ => return None,
        })
    }
}

/// An RPC frame's head: version, kind (or, in a reply, the status byte then a zero), body length.
pub const RPC_HEAD: usize = 1 + 2 + 4;

pub fn rpc_request_head(kind: u16, len: u32) -> [u8; RPC_HEAD] {
    let mut h = [0u8; RPC_HEAD];
    h[0] = VERSION;
    h[1..3].copy_from_slice(&kind.to_be_bytes());
    h[3..7].copy_from_slice(&len.to_be_bytes());
    h
}

pub fn rpc_reply_head(status: Status, len: u32) -> [u8; RPC_HEAD] {
    let mut h = [0u8; RPC_HEAD];
    h[0] = VERSION;
    h[1] = status as u8;
    h[3..7].copy_from_slice(&len.to_be_bytes());
    h
}

/// (version, kind or status word, length)
pub fn parse_head(h: &[u8; RPC_HEAD]) -> (u8, u16, u32) {
    (h[0], u16::from_be_bytes([h[1], h[2]]), u32::from_be_bytes([h[3], h[4], h[5], h[6]]))
}

/// The body of [`HELLO`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    /// The kinds this device handles.
    pub kinds: Vec<u16>,
    /// The app's version, for diagnostics.
    pub app: String,
    /// Whether this device can serve blobs now (a phone asleep in the background cannot).
    pub serves_blobs: bool,
}

/// A blob request: version, BLAKE3 hash, offset to resume from.
pub const BLOB_REQUEST: usize = 1 + 32 + 8;
/// A blob reply's head: version, [`BlobStatus`], the blob's whole size. The bytes from the offset follow, on `Ok` only.
pub const BLOB_REPLY: usize = 1 + 1 + 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum BlobStatus {
    Ok = 0,
    NotFound = 1,
    /// The connection has no direct path: nothing is sent over a relay (LINK.md, "Blobs").
    NotDirect = 2,
    Busy = 3,
    Version = 4,
    NotApproved = 5,
    /// The offset is past the blob's end.
    BadOffset = 6,
}

impl BlobStatus {
    pub fn from_u8(b: u8) -> Option<BlobStatus> {
        Some(match b {
            0 => BlobStatus::Ok,
            1 => BlobStatus::NotFound,
            2 => BlobStatus::NotDirect,
            3 => BlobStatus::Busy,
            4 => BlobStatus::Version,
            5 => BlobStatus::NotApproved,
            6 => BlobStatus::BadOffset,
            _ => return None,
        })
    }
}

pub fn blob_request(hash: &[u8; 32], offset: u64) -> [u8; BLOB_REQUEST] {
    let mut r = [0u8; BLOB_REQUEST];
    r[0] = VERSION;
    r[1..33].copy_from_slice(hash);
    r[33..41].copy_from_slice(&offset.to_be_bytes());
    r
}

pub fn blob_reply(status: BlobStatus, size: u64) -> [u8; BLOB_REPLY] {
    let mut r = [0u8; BLOB_REPLY];
    r[0] = VERSION;
    r[1] = status as u8;
    r[2..10].copy_from_slice(&size.to_be_bytes());
    r
}

/// What a device publishes about how to reach it (the mailbox item `link/<device_id>`'s opaque payload, F-api.md §4;
/// the mailbox encrypts it under the sync key, so the server reads none of it). At most [`MAX_RECORD`] bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkRecord {
    pub v: u8,
    /// The device's own public key (it must match the item's id; a record for another key is ignored).
    pub device: [u8; 32],
    /// Its direct addresses: interfaces, and what the router mapped for it.
    pub direct: Vec<SocketAddr>,
    /// The relay it can be reached through, if it uses one (LINK.md: none by default).
    pub relay: Option<String>,
    /// When it was made (Unix milliseconds): of two records the newer wins.
    pub at_ms: u64,
    /// This device cannot be called (its firewall blocks incoming connections): it calls out when it needs, and the
    /// others do not dial it in vain.
    pub outbound_only: bool,
}

pub const MAX_RECORD: usize = 1024;
/// At most this many direct addresses are published (the rest are dropped, LAN ones first kept).
pub const MAX_DIRECT: usize = 16;

impl LinkRecord {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut r = self.clone();
        r.direct.truncate(MAX_DIRECT);
        postcard::to_stdvec(&r).unwrap_or_default()
    }

    /// `None` for anything too large, of a newer version or not a record.
    pub fn from_bytes(b: &[u8]) -> Option<LinkRecord> {
        if b.len() > MAX_RECORD {
            return None;
        }
        let r: LinkRecord = postcard::from_bytes(b).ok()?;
        (r.v == 1 && r.direct.len() <= MAX_DIRECT).then_some(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_one_number_and_sane_limits() {
        for (i, a) in KINDS.iter().enumerate() {
            assert!(a.max_request > 0 && a.max_reply > 0 && a.max_request <= 1 << 20 && a.max_reply <= 1 << 20, "{}", a.name);
            for b in &KINDS[i + 1..] {
                assert_ne!(a.id, b.id, "{} and {}", a.name, b.name);
            }
        }
    }

    #[test]
    fn a_record_survives_the_trip_and_garbage_is_none() {
        let r = LinkRecord { v: 1, device: [7; 32], direct: vec!["192.168.1.20:4433".parse().unwrap()], relay: None, at_ms: 5, outbound_only: true };
        assert_eq!(LinkRecord::from_bytes(&r.to_bytes()), Some(r));
        assert_eq!(LinkRecord::from_bytes(&[1, 2, 3]), None);
        assert_eq!(LinkRecord::from_bytes(&vec![0; MAX_RECORD + 1]), None);
        let newer = LinkRecord { v: 2, ..Default::default() };
        assert_eq!(LinkRecord::from_bytes(&newer.to_bytes()), None);
    }
}
