//! What travels through the server, and how each device judges it (DESIGN-V2 §3, §4, §6 with amendments A3, A5): key envelopes
//! bound to a position of the verified log, mailbox items whose whole header is authenticated and signed by their writer, and the
//! pairing session's values. Nothing the server adds outside these signed or authenticated bytes is believed.

use crate::enc::{sha256, Enc, Hash};
use crate::ids::DeviceId;
use crate::keys::{random32, verify, DeviceKey, Ring, Sig};
use crate::log::{Chain, Ctx};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use zeroize::Zeroizing;

/// The most a ciphertext may hold (server cap: 16 KB).
pub const MAX_ITEM: usize = 16 * 1024;

/// The sync keys sealed to one device, at one position of the log, signed by the member who made it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    pub to: DeviceId,
    pub epoch: u32,
    pub log_seq: u64,
    #[serde(with = "crate::ids::b64_32")]
    pub log_hash: Hash,
    pub by: DeviceId,
    #[serde(default, with = "crate::ids::b64_32_opt")]
    pub transcript: Option<Hash>,
    #[serde(with = "crate::ids::b64_vec")]
    pub sealed: Vec<u8>,
    #[serde(with = "crate::ids::b64_64")]
    pub sig: Sig,
}

impl Envelope {
    fn signed_bytes(&self, ctx: &Ctx) -> Vec<u8> {
        Enc::new("orbiters-envelope/2")
            .str(&ctx.env)
            .u64(ctx.member)
            .bytes(self.to.as_bytes())
            .u32(self.epoch)
            .u64(self.log_seq)
            .bytes(&self.log_hash)
            .bytes(self.by.as_bytes())
            .opt(self.transcript.as_ref())
            .bytes(&sha256(&self.sealed))
            .done()
    }

    /// `ring` sealed to `to` by `key`, bound to the chain's head.
    pub fn make(ctx: &Ctx, key: &DeviceKey, chain: &Chain, ring: &Ring, to: &DeviceId, transcript: Option<Hash>) -> anyhow::Result<Self> {
        let mut e = Envelope {
            to: *to,
            epoch: chain.epoch(),
            log_seq: chain.head_seq,
            log_hash: chain.head_hash,
            by: key.id(),
            transcript,
            sealed: ring.seal_to(to)?,
            sig: [0; 64],
        };
        e.sig = key.sign(&e.signed_bytes(ctx));
        Ok(e)
    }

    /// The keys it carries, if it is for `me`, made by a member at a position of `chain`, for that position's epoch, and
    /// signed. `transcript`: what an `add` envelope must carry (a joining device's frozen one).
    pub fn open(&self, chain: &Chain, me: &DeviceKey, transcript: Option<&Hash>) -> Option<Ring> {
        let ctx = &chain.ctx;
        let ok = self.to == me.id()
            && chain.hash_at(self.log_seq) == Some(self.log_hash)
            && chain.member_at(&self.by, self.log_seq)
            && chain.member_at(&self.to, self.log_seq)
            && chain.epoch_at(self.log_seq) == Some(self.epoch)
            && transcript.is_none_or(|t| self.transcript.as_ref() == Some(t))
            && verify(&self.by, &self.signed_bytes(ctx), &self.sig);
        if !ok {
            return None;
        }
        let ring = Ring::open(me, &self.sealed).ok()?;
        (ring.epoch() == Some(self.epoch)).then_some(ring)
    }
}

/// A mailbox item's header: all of it in the associated data and in the writer's signature.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    pub kind: String,
    pub id: String,
    /// The server's compare-and-set sequence of this id (the stored version + 1); the order of versions is the server's change
    /// counter (A16).
    pub version: u64,
    pub epoch: u32,
    /// Unix ms.
    pub expires_at: u64,
    /// A tombstone: no ciphertext.
    pub deleted: bool,
    pub writer: DeviceId,
    /// The writer's verified log head when it wrote (amendment A3).
    pub log_seq: u64,
}

impl Header {
    pub fn bytes(&self, ctx: &Ctx) -> Vec<u8> {
        Enc::new("orbiters-item/2")
            .str(&ctx.env)
            .u64(ctx.member)
            .str(&self.kind)
            .str(&self.id)
            .u64(self.version)
            .u32(self.epoch)
            .u64(self.expires_at)
            .flag(self.deleted)
            .bytes(self.writer.as_bytes())
            .u64(self.log_seq)
            .done()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    #[serde(flatten)]
    pub header: Header,
    #[serde(with = "crate::ids::b64_vec")]
    pub ciphertext: Vec<u8>,
    #[serde(with = "crate::ids::b64_64")]
    pub sig: Sig,
}

/// What a device makes of an item.
#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    /// Authentic: its plaintext (`None` for a tombstone).
    Valid(Option<Zeroizing<Vec<u8>>>),
    /// Not judgeable yet (a log position or an epoch this device does not hold): read again later, never marked seen.
    Unresolved,
    /// Not authentic: ignored.
    Invalid,
}

fn item_key(ring: &Ring, epoch: u32, kind: &str) -> Option<Zeroizing<[u8; 32]>> {
    let key = ring.get(epoch)?;
    let mut out = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(Some(b"orbiters-item/2"), key.bytes()).expand(&[b"item\0".as_slice(), kind.as_bytes()].concat(), out.as_mut()).ok()?;
    Some(out)
}

fn sig_bytes(ctx: &Ctx, header: &Header, ciphertext: &[u8]) -> Vec<u8> {
    Enc::new("orbiters-item-sig/2").bytes(&header.bytes(ctx)).bytes(&sha256(ciphertext)).done()
}

impl Item {
    /// An item written by `key` at the chain's head under its current epoch. `plain`: `None` for a tombstone.
    pub fn seal(ctx: &Ctx, key: &DeviceKey, chain: &Chain, ring: &Ring, kind: &str, id: &str, version: u64, expires_at: u64, plain: Option<&[u8]>) -> anyhow::Result<Self> {
        let header = Header { kind: kind.into(), id: id.into(), version, epoch: chain.epoch(), expires_at, deleted: plain.is_none(), writer: key.id(), log_seq: chain.head_seq };
        let ciphertext = match plain {
            None => Vec::new(),
            Some(plain) => {
                let k = item_key(ring, header.epoch, kind).ok_or_else(|| anyhow::anyhow!("no key for this epoch"))?;
                let cipher = XChaCha20Poly1305::new(k.as_ref().into());
                let nonce: [u8; 24] = random32()[..24].try_into().unwrap_or([0; 24]);
                let sealed = cipher.encrypt(XNonce::from_slice(&nonce), Payload { msg: plain, aad: &header.bytes(ctx) }).map_err(|_| anyhow::anyhow!("not sealed"))?;
                [nonce.to_vec(), sealed].concat()
            }
        };
        anyhow::ensure!(ciphertext.len() <= MAX_ITEM, "the item is too large");
        let sig = key.sign(&sig_bytes(ctx, &header, &ciphertext));
        Ok(Item { header, ciphertext, sig })
    }

    /// Whether this item is authentic for this device, now (amendment A3's rule).
    pub fn judge(&self, chain: &Chain, ring: &Ring) -> Verdict {
        let ctx = &chain.ctx;
        let h = &self.header;
        if h.log_seq > chain.head_seq {
            return Verdict::Unresolved;
        }
        if !verify(&h.writer, &sig_bytes(ctx, h, &self.ciphertext), &self.sig) || !chain.member_at(&h.writer, h.log_seq) || chain.epoch_at(h.log_seq) != Some(h.epoch) {
            return Verdict::Invalid;
        }
        // A writer removed (or gone) since: only what it wrote at a position before (A3, by position only: the honest server
        // refuses a non-member's writes, A15, and no clock is compared, A16).
        if let Some((gone_seq, _)) = chain.spans.get(&h.writer).and_then(|s| s.gone) {
            if h.log_seq >= gone_seq {
                return Verdict::Invalid;
            }
        }
        if h.deleted {
            return if self.ciphertext.is_empty() { Verdict::Valid(None) } else { Verdict::Invalid };
        }
        let Some(k) = item_key(ring, h.epoch, &h.kind) else { return Verdict::Unresolved };
        if self.ciphertext.len() < 24 {
            return Verdict::Invalid;
        }
        let cipher = XChaCha20Poly1305::new(k.as_ref().into());
        match cipher.decrypt(XNonce::from_slice(&self.ciphertext[..24]), Payload { msg: &self.ciphertext[24..], aad: &h.bytes(ctx) }) {
            Ok(plain) => Verdict::Valid(Some(Zeroizing::new(plain))),
            Err(_) => Verdict::Invalid,
        }
    }
}

/// The id an item about `source` has in `kind`: a keyed hash under a key derived from epoch 0's (constant for a log), so the
/// server never sees what it names.
pub fn item_id(ring: &Ring, kind: &str, source: &str) -> Option<String> {
    use hmac::{Hmac, Mac};
    let k = item_key(ring, 0, &format!("id:{kind}"))?;
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(k.as_ref()).ok()?;
    mac.update(source.as_bytes());
    Some(mac.finalize().into_bytes()[..16].iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log::{Entry, Op};

    #[test]
    fn an_item_is_authentic_only_as_written_by_a_member_at_its_position() {
        let ctx = Ctx { env: "production".into(), member: 3 };
        let (a, b) = (DeviceKey::generate(), DeviceKey::generate());
        let g = Entry::make(&ctx, &a, 0, [0; 32], Op::Genesis, a.id(), None, 0, 1, Some([5; 32]));
        let mut chain = Chain::start(&ctx, &g).unwrap();
        let ring = Ring::first();
        let item = Item::seal(&ctx, &a, &chain, &ring, "alert", "x1", 5_000, 99, Some(b"hello")).unwrap();
        assert!(matches!(item.judge(&chain, &ring), Verdict::Valid(Some(ref p)) if &***p == b"hello"));
        // Every header field is bound: another id, version, expiry, member, or a stranger's signature.
        for f in [|i: &mut Item| i.header.id = "x2".into(), |i: &mut Item| i.header.version += 1, |i: &mut Item| i.header.expires_at += 1, |i: &mut Item| i.header.deleted = true] {
            let mut bad = item.clone();
            f(&mut bad);
            assert_eq!(bad.judge(&chain, &ring), Verdict::Invalid);
        }
        let other = Chain::start(&Ctx { env: "production".into(), member: 4 }, &Entry::make(&Ctx { env: "production".into(), member: 4 }, &a, 0, [0; 32], Op::Genesis, a.id(), None, 0, 1, Some([5; 32]))).unwrap();
        assert_eq!(item.judge(&other, &ring), Verdict::Invalid);
        let stranger = Item::seal(&ctx, &b, &chain, &ring, "alert", "x1", 6_000, 99, Some(b"evil")).unwrap();
        assert_eq!(stranger.judge(&chain, &ring), Verdict::Invalid);
        // A position ahead of this device: unresolved.
        let mut ahead = item.clone();
        ahead.header.log_seq = 9;
        assert_eq!(ahead.judge(&chain, &ring), Verdict::Unresolved);
        // After b is added then removed, what b writes later is refused.
        chain.extend(&Entry::make(&ctx, &a, 1, chain.head_hash, Op::Add, b.id(), Some([1; 32]), 0, 2, None)).unwrap();
        let before = Item::seal(&ctx, &b, &chain, &ring, "alert", "y", 1_000, 99, Some(b"ok")).unwrap();
        chain.extend(&Entry::make(&ctx, &a, 2, chain.head_hash, Op::Remove, b.id(), None, 1, 2, Some([5; 32]))).unwrap();
        assert!(matches!(before.judge(&chain, &ring), Verdict::Valid(_)));
        let late = Item::seal(&ctx, &b, &chain, &ring.next(), "alert", "y", 9_000, 99, Some(b"late")).unwrap();
        assert_eq!(late.judge(&chain, &ring.next()), Verdict::Invalid, "written at a position after its removal");
    }
}
