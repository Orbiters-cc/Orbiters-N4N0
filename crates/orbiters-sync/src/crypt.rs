//! What the server stores and relays, encrypted under keys derived from the sync key (HKDF-SHA256, one purpose label each):
//! XChaCha20-Poly1305 with a random nonce, the associated data naming the member, the kind, the item and its version and epoch,
//! so that the server cannot move a ciphertext to another item, member or version unnoticed. Item ids that name VRChat things
//! are keyed hashes ([`item_id`]): the server never sees a VRChat id.

use crate::ids::{b64u, from_b64u};
use crate::keys::{KeyRing, SyncKey};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use zeroize::Zeroizing;

const SALT: &[u8] = b"orbiters-sync/1";
const NONCE: usize = 24;

fn derive(key: &SyncKey, info: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut out = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(Some(SALT), key.bytes()).expand(info, out.as_mut()).expect("32 bytes is a valid HKDF length");
    out
}

fn seal(key: &SyncKey, info: &[u8], aad: &[u8], plain: &[u8]) -> String {
    let cipher = XChaCha20Poly1305::new(derive(key, info).as_ref().into());
    let mut nonce = [0u8; NONCE];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut nonce);
    let sealed = cipher.encrypt(XNonce::from_slice(&nonce), Payload { msg: plain, aad }).expect("encryption of a bounded message");
    let mut out = nonce.to_vec();
    out.extend_from_slice(&sealed);
    b64u(&out)
}

fn open(key: &SyncKey, info: &[u8], aad: &[u8], sealed: &str) -> anyhow::Result<Zeroizing<Vec<u8>>> {
    let bytes = from_b64u(sealed)?;
    anyhow::ensure!(bytes.len() > NONCE, "too short");
    let cipher = XChaCha20Poly1305::new(derive(key, info).as_ref().into());
    let plain = cipher.decrypt(XNonce::from_slice(&bytes[..NONCE]), Payload { msg: &bytes[NONCE..], aad }).map_err(|_| anyhow::anyhow!("the item could not be opened"))?;
    Ok(Zeroizing::new(plain))
}

fn item_aad(member_id: u64, kind: &str, id: &str, version: u32, epoch: u32) -> Vec<u8> {
    format!("orbiters-mailbox/1\0{member_id}\0{kind}\0{id}\0{version}\0{epoch}").into_bytes()
}

fn item_info(kind: &str) -> Vec<u8> {
    [b"mailbox\0".as_slice(), kind.as_bytes()].concat()
}

/// A mailbox item's ciphertext, under the ring's current epoch (returned with it).
pub fn seal_item(ring: &KeyRing, kind: &str, id: &str, version: u32, plain: &[u8]) -> anyhow::Result<(u32, String)> {
    let epoch = ring.epoch();
    let key = ring.current().ok_or_else(|| anyhow::anyhow!("no sync key"))?;
    Ok((epoch, seal(key, &item_info(kind), &item_aad(ring.member_id, kind, id, version, epoch), plain)))
}

/// A mailbox item's plaintext; fails for another member, kind, id, version or epoch than it was sealed for.
pub fn open_item(ring: &KeyRing, kind: &str, id: &str, version: u32, epoch: u32, sealed: &str) -> anyhow::Result<Zeroizing<Vec<u8>>> {
    let key = ring.get(epoch).ok_or_else(|| anyhow::anyhow!("no key for epoch {epoch}"))?;
    open(key, &item_info(kind), &item_aad(ring.member_id, kind, id, version, epoch), sealed)
}

fn message_aad(member_id: u64, from: &str, to: &str) -> Vec<u8> {
    format!("orbiters-message/1\0{member_id}\0{from}\0{to}").into_bytes()
}

/// A direct message's ciphertext (`to` a device id or "*"). The plaintext carries the sender's own id of it, against replays.
pub fn seal_message(ring: &KeyRing, from: &str, to: &str, plain: &[u8]) -> anyhow::Result<(u32, String)> {
    let key = ring.current().ok_or_else(|| anyhow::anyhow!("no sync key"))?;
    Ok((ring.epoch(), seal(key, b"message\0", &message_aad(ring.member_id, from, to), plain)))
}

pub fn open_message(ring: &KeyRing, epoch: u32, from: &str, to: &str, sealed: &str) -> anyhow::Result<Zeroizing<Vec<u8>>> {
    let key = ring.get(epoch).ok_or_else(|| anyhow::anyhow!("no key for epoch {epoch}"))?;
    open(key, b"message\0", &message_aad(ring.member_id, from, to), sealed)
}

/// The mailbox id of an item about `source` (a VRChat notification id, a watch…): HMAC-SHA256 under a key derived from the ring's
/// id key for the kind, 32 hex characters, the same across key rotations ([`KeyRing::id_key`]).
pub fn item_id(ring: &KeyRing, kind: &str, source: &str) -> anyhow::Result<String> {
    let derived = derive(ring.id_key(), &[b"id\0".as_slice(), kind.as_bytes()].concat());
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(derived.as_ref()).expect("any key length");
    mac.update(source.as_bytes());
    let tag = mac.finalize().into_bytes();
    Ok(tag[..16].iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_opens_only_as_the_item_it_was_sealed_for() {
        let ring = KeyRing::new("p", 9, 1);
        let (epoch, sealed) = seal_item(&ring, "invite", "abc", 3, b"hello").unwrap();
        assert_eq!(epoch, 1);
        assert_eq!(&**open_item(&ring, "invite", "abc", 3, 1, &sealed).unwrap(), b"hello");
        for (kind, id, version) in [("dismissed", "abc", 3), ("invite", "abd", 3), ("invite", "abc", 4)] {
            assert!(open_item(&ring, kind, id, version, 1, &sealed).is_err(), "{kind} {id} {version}");
        }
        let mut other_member = ring.clone();
        other_member.member_id = 10;
        assert!(open_item(&other_member, "invite", "abc", 3, 1, &sealed).is_err());
        assert!(open_item(&KeyRing::new("p", 9, 1), "invite", "abc", 3, 1, &sealed).is_err());
        // A flipped byte.
        let mut bytes = from_b64u(&sealed).unwrap();
        bytes[30] ^= 1;
        assert!(open_item(&ring, "invite", "abc", 3, 1, &b64u(&bytes)).is_err());
    }

    #[test]
    fn an_item_of_an_earlier_epoch_opens_after_a_rotation() {
        let ring = KeyRing::new("p", 9, 1);
        let (_, sealed) = seal_item(&ring, "k", "i", 1, b"x").unwrap();
        let rotated = ring.rotated();
        assert_eq!(&**open_item(&rotated, "k", "i", 1, 1, &sealed).unwrap(), b"x");
        assert_eq!(seal_item(&rotated, "k", "i", 2, b"y").unwrap().0, 2);
    }

    #[test]
    fn messages_are_bound_to_sender_and_receiver_and_ids_hide_their_source() {
        let ring = KeyRing::new("p", 1, 1);
        let (epoch, sealed) = seal_message(&ring, "A", "B", b"hi").unwrap();
        assert_eq!(&**open_message(&ring, epoch, "A", "B", &sealed).unwrap(), b"hi");
        assert!(open_message(&ring, epoch, "A", "C", &sealed).is_err());
        assert!(open_message(&ring, epoch, "C", "B", &sealed).is_err());
        let id = item_id(&ring, "invite", "not_0000").unwrap();
        assert_eq!(id.len(), 32);
        assert!(!id.contains("not_"));
        assert_eq!(id, item_id(&ring, "invite", "not_0000").unwrap());
        assert_ne!(id, item_id(&ring, "dismissed", "not_0000").unwrap());
        assert_ne!(id, item_id(&KeyRing::new("p", 1, 1), "invite", "not_0000").unwrap());
        // A rotation keeps the ids.
        assert_eq!(id, item_id(&ring.rotated(), "invite", "not_0000").unwrap());
    }
}
