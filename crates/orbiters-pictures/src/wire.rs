//! The bodies of stream P's RPC kinds (`orbiters_link::wire::PICTURE_INDEX`, `PICTURE_PREPARE`) and of the mailbox
//! pointer. postcard, a version byte first; anything of another version or too large is refused (never an error that
//! stops the other side).

use crate::{Entry, Id};
use serde::{Deserialize, Serialize};

pub const VERSION: u8 = 1;

/// The largest index page a device writes, under the kind's reply limit (512 KiB) with room for the frame.
pub const MAX_PAGE: u32 = 480 * 1024;
/// At most this many ids in one "have these ready".
pub const MAX_PREPARE: usize = 64;

/// "Your index, after change `after` of generation `generation`, at most `max_bytes`." A whole read (`fresh`, after a
/// reset or a new generation) names the change it started at (`start`): it needs only what is live, and the removals made
/// since it started, so the index's oldest kept removal cannot send it back to the beginning (review B11) — unless removals
/// made since its start were dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexAsk {
    pub v: u8,
    pub generation: u64,
    pub after: u64,
    pub max_bytes: u32,
    pub fresh: bool,
    pub start: u64,
}

/// A page of an index: the changes numbered above `from`, in order, up to `next`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexPage {
    pub v: u8,
    pub generation: u64,
    /// The asker's cursor could not be continued (another generation, or tombstones it needed were dropped): this page
    /// starts the whole index again from the beginning (`from` = 0).
    pub reset: bool,
    /// The change this page continues from (what was asked, or 0 on a reset).
    pub from: u64,
    /// A whole read's start (the head when it began; given by a reset page, echoed after).
    pub start: u64,
    /// The last change number in this page (the next ask's `after`).
    pub next: u64,
    /// The index's newest change number now.
    pub head: u64,
    pub more: bool,
    pub entries: Vec<Entry>,
    /// Pictures no longer on that device (removed from its index), never on a reset page.
    pub removed: Vec<Id>,
}

/// "Have these ready": thumbnails, and 3D captures' file lists.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrepareAsk {
    pub v: u8,
    pub thumbs: Vec<Id>,
    pub captures: Vec<Id>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ready {
    /// Ready: the blob's hash and size.
    Blob(Id, u64),
    /// Being made: ask again in a moment.
    Pending,
    /// Not in this device's index (deleted meanwhile).
    Unknown,
    /// Could not be made (an unreadable file).
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrepareReply {
    pub v: u8,
    pub thumbs: Vec<(Id, Ready)>,
    pub captures: Vec<(Id, Ready)>,
}

/// The mailbox pointer (kind [`POINTER_KIND`], about the device that writes it): "my index is at generation `g`, change
/// `n`". Two numbers, encrypted by the mailbox; no name, world, person or hash of a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pointer {
    pub g: u64,
    pub n: u64,
}

pub const POINTER_KIND: &str = "pictures";

pub fn encode<T: Serialize>(v: &T) -> Vec<u8> {
    postcard::to_stdvec(v).unwrap_or_default()
}

pub fn decode_ask(b: &[u8]) -> Option<IndexAsk> {
    let a: IndexAsk = postcard::from_bytes(b).ok()?;
    (a.v == VERSION).then_some(a)
}

// Postcard v1 readers stop after the container. Append exactly one little
// endian u32 per video, in entry order. Never allocate from a supplied count.
// Existing databases and pages with no trailer mean unknown lengths.
pub(crate) fn write_lengths<'a>(out: &mut Vec<u8>, entries: impl IntoIterator<Item = &'a Entry>) {
    for entry in entries {
        if entry.kind == crate::Kind::Video {
            out.extend_from_slice(&entry.duration_s.to_le_bytes());
        }
    }
}

pub(crate) fn read_lengths<'a>(mut tail: &[u8], entries: impl IntoIterator<Item = &'a mut Entry>) -> Option<()> {
    if tail.is_empty() {
        return Some(());
    }
    for entry in entries {
        if entry.kind == crate::Kind::Video {
            let (len, rest) = tail.split_at_checked(4)?;
            entry.duration_s = u32::from_le_bytes(len.try_into().ok()?);
            tail = rest;
        }
    }
    tail.is_empty().then_some(())
}

pub fn encode_page(page: &IndexPage) -> Vec<u8> {
    let mut bytes = encode(page);
    write_lengths(&mut bytes, &page.entries);
    bytes
}

pub fn decode_page(b: &[u8]) -> Option<IndexPage> {
    if b.len() > 512 * 1024 {
        return None;
    }
    let (mut p, tail) = postcard::take_from_bytes::<IndexPage>(b).ok()?;
    read_lengths(tail, &mut p.entries)?;
    (p.v == VERSION).then_some(p)
}

pub fn decode_prepare(b: &[u8]) -> Option<PrepareAsk> {
    let a: PrepareAsk = postcard::from_bytes(b).ok()?;
    (a.v == VERSION && a.thumbs.len() + a.captures.len() <= MAX_PREPARE).then_some(a)
}

pub fn decode_prepared(b: &[u8]) -> Option<PrepareReply> {
    let r: PrepareReply = postcard::from_bytes(b).ok()?;
    (r.v == VERSION && r.thumbs.len() + r.captures.len() <= MAX_PREPARE).then_some(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_prepare_fits_the_kinds_limits() {
        let ask = PrepareAsk { v: VERSION, thumbs: vec![[1; 32]; MAX_PREPARE], captures: vec![] };
        assert!(encode(&ask).len() as u32 <= orbiters_link::wire::PICTURE_PREPARE.max_request);
        let reply = PrepareReply { v: VERSION, thumbs: vec![([1; 32], Ready::Blob([2; 32], u64::MAX)); MAX_PREPARE], captures: vec![] };
        assert!(encode(&reply).len() as u32 <= orbiters_link::wire::PICTURE_PREPARE.max_reply);
        let ask = IndexAsk { v: VERSION, generation: u64::MAX, after: u64::MAX, max_bytes: u32::MAX, fresh: true, start: u64::MAX };
        assert!(encode(&ask).len() as u32 <= orbiters_link::wire::PICTURE_INDEX.max_request);
        assert!(MAX_PAGE + 1024 <= orbiters_link::wire::PICTURE_INDEX.max_reply);
    }

    #[test]
    fn video_lengths_preserve_v1_pages_in_both_directions() {
        let mut video = crate::index::entry(3);
        video.kind = crate::Kind::Video;
        video.duration_s = 4021;
        let page = IndexPage { v: VERSION, entries: vec![crate::index::entry(2), video], ..Default::default() };
        let mut bytes = encode_page(&page);
        assert_eq!(decode_page(&bytes).unwrap(), page);
        let old: IndexPage = postcard::from_bytes(&bytes).unwrap();
        assert_eq!(old.entries[1].duration_s, 0);
        assert_eq!(decode_page(&encode(&old)).unwrap(), old);
        bytes.pop();
        assert!(decode_page(&bytes).is_none());
    }

    #[test]
    fn another_version_or_garbage_is_refused() {
        assert_eq!(decode_ask(&encode(&IndexAsk { v: 2, generation: 1, after: 0, max_bytes: 9, fresh: false, start: 0 })), None);
        assert_eq!(decode_page(&[0xff, 0xff, 3]), None);
    }
}
