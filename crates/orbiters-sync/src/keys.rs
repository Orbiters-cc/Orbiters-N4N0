//! The device key (Ed25519) and the member's sync key ring.
//!
//! A ring holds the current sync key and up to [`KEPT_EPOCHS`] - 1 earlier ones, so items still sealed under an older epoch can be
//! read and written again under the current one. A ring travels only sealed to one device: libsodium's sealed box to the X25519
//! key of that device's Ed25519 key (Edwards to Montgomery for the public half, the signing key's scalar for the secret half).

use crate::ids::{b64u, from_b64u, DeviceId};
use ed25519_dalek::{Signer, SigningKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

/// How many epochs a ring keeps (the current one and earlier ones).
pub const KEPT_EPOCHS: usize = 4;

/// 32 random bytes from the operating system.
pub fn random32() -> Zeroizing<[u8; 32]> {
    let mut bytes = Zeroizing::new([0u8; 32]);
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, bytes.as_mut());
    bytes
}

/// This install's device key. Its secret is zeroed when dropped and never shown by `Debug`.
pub struct DeviceKey(SigningKey);

impl DeviceKey {
    pub fn generate() -> Self {
        Self(SigningKey::from_bytes(&random32()))
    }

    pub fn from_bytes(secret: &[u8; 32]) -> Self {
        Self(SigningKey::from_bytes(secret))
    }

    /// The secret, to be kept in the platform's protected store.
    pub fn to_bytes(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.0.to_bytes())
    }

    pub fn id(&self) -> DeviceId {
        DeviceId::from_bytes(self.0.verifying_key().to_bytes())
    }

    /// The signature the server's possession check asks for (`POST /n4n0/devices/session`).
    pub fn sign_session(&self, member_id: u64, nonce: &str) -> String {
        let message = format!("orbiters-device/1 session\n{member_id}\n{}\n{nonce}", self.id());
        b64u(&self.0.sign(message.as_bytes()).to_bytes())
    }

    /// This device's signature on a key envelope it sealed (review B02): who sealed which ring to whom, for which account and
    /// epoch, over the sealed bytes' digest.
    pub fn sign_envelope(&self, scope: &str, member_id: u64, recipient: &DeviceId, epoch: u32, sealed: &str) -> String {
        b64u(&self.0.sign(envelope_message(scope, member_id, recipient, epoch, sealed).as_bytes()).to_bytes())
    }

    fn box_secret(&self) -> crypto_box::SecretKey {
        crypto_box::SecretKey::from(*Zeroizing::new(self.0.to_scalar_bytes()))
    }
}

impl std::fmt::Debug for DeviceKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DeviceKey({})", self.id())
    }
}

fn envelope_message(scope: &str, member_id: u64, recipient: &DeviceId, epoch: u32, sealed: &str) -> String {
    let digest = Sha256::digest(sealed.as_bytes());
    format!("orbiters-envelope/1\n{scope}\n{member_id}\n{recipient}\n{epoch}\n{}", b64u(&digest))
}

/// Whether `signature` is `sealer`'s on this envelope ([`DeviceKey::sign_envelope`]); strict Ed25519 verification.
pub fn verify_envelope(sealer: &DeviceId, scope: &str, member_id: u64, recipient: &DeviceId, epoch: u32, sealed: &str, signature: &str) -> bool {
    let Ok(key) = ed25519_dalek::VerifyingKey::from_bytes(sealer.as_bytes()) else { return false };
    let Ok(bytes) = from_b64u(signature) else { return false };
    let Ok(sig) = ed25519_dalek::Signature::from_slice(&bytes) else { return false };
    !key.is_weak() && key.verify_strict(envelope_message(scope, member_id, recipient, epoch, sealed).as_bytes(), &sig).is_ok()
}

/// The X25519 public key a device's id seals to. `None` for bytes that are no Ed25519 point.
fn box_public(id: &DeviceId) -> Option<crypto_box::PublicKey> {
    let key = ed25519_dalek::VerifyingKey::from_bytes(id.as_bytes()).ok()?;
    // A small-order key would make every box to it readable by anyone.
    if key.is_weak() {
        return None;
    }
    Some(crypto_box::PublicKey::from(key.to_montgomery().to_bytes()))
}

/// One epoch's sync key.
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct SyncKey([u8; 32]);

impl SyncKey {
    pub fn generate() -> Self {
        Self(*random32())
    }

    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl std::fmt::Debug for SyncKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SyncKey(…)")
    }
}

/// The member's sync keys by epoch, which member they are for, and the key item ids are made with.
///
/// The id key does not change when a device is removed (only at "Start over"): an item about the same thing keeps its id across
/// rotations. A removed device that kept it can tell which ids name the things it already knew of; it can read nothing.
///
/// `scope` names the environment (production, development…) the account is of: a ring of one is never taken for the other's
/// (review B06). `roster` is the set of approved devices as its sealer trusted them when sealing (review B03).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRing {
    pub member_id: u64,
    pub scope: String,
    keys: BTreeMap<u32, SyncKey>,
    id_key: SyncKey,
    pub roster: BTreeSet<DeviceId>,
}

#[derive(Serialize, Deserialize)]
struct Sealed {
    v: u32,
    member_id: u64,
    #[serde(default)]
    scope: String,
    keys: Vec<SealedKey>,
    id_key: String,
    #[serde(default)]
    roster: Vec<DeviceId>,
}

#[derive(Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
struct SealedKey {
    #[zeroize(skip)]
    epoch: u32,
    key: String,
}

impl KeyRing {
    /// A ring of one new key at `epoch` (a first device, or "Start over").
    pub fn new(scope: &str, member_id: u64, epoch: u32) -> Self {
        Self { member_id, scope: scope.to_string(), keys: BTreeMap::from([(epoch, SyncKey::generate())]), id_key: SyncKey::generate(), roster: BTreeSet::new() }
    }

    /// The ring with a new key for the next epoch (a device was removed); the oldest go past [`KEPT_EPOCHS`].
    pub fn rotated(&self) -> Self {
        self.rotated_keeping(&BTreeSet::new())
    }

    /// [`Self::rotated`], keeping besides every epoch in `needed` (live items still under it: review B07).
    pub fn rotated_keeping(&self, needed: &BTreeSet<u32>) -> Self {
        let mut keys = self.keys.clone();
        let next = self.epoch() + 1;
        keys.insert(next, SyncKey::generate());
        let newest: BTreeSet<u32> = keys.keys().rev().take(KEPT_EPOCHS).copied().collect();
        keys.retain(|e, _| newest.contains(e) || needed.contains(e));
        Self { member_id: self.member_id, scope: self.scope.clone(), keys, id_key: self.id_key.clone(), roster: self.roster.clone() }
    }

    /// The same keys, with this roster.
    pub fn with_roster(mut self, roster: &BTreeSet<DeviceId>) -> Self {
        self.roster = roster.clone();
        self
    }

    /// The epochs it holds.
    pub fn epochs(&self) -> BTreeSet<u32> {
        self.keys.keys().copied().collect()
    }

    /// The key [`crate::crypt::item_id`] derives from.
    pub fn id_key(&self) -> &SyncKey {
        &self.id_key
    }

    pub fn epoch(&self) -> u32 {
        self.keys.last_key_value().map_or(0, |(e, _)| *e)
    }

    pub fn current(&self) -> Option<&SyncKey> {
        self.keys.last_key_value().map(|(_, k)| k)
    }

    pub fn get(&self, epoch: u32) -> Option<&SyncKey> {
        self.keys.get(&epoch)
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Sealed to `to` (base64url), for the server to keep for that device.
    pub fn seal_to(&self, to: &DeviceId) -> anyhow::Result<String> {
        let public = box_public(to).ok_or_else(|| anyhow::anyhow!("not a device key"))?;
        let plain = self.export();
        let sealed = public.seal(&mut rand_core::OsRng, &plain).map_err(|_| anyhow::anyhow!("the key could not be sealed"))?;
        Ok(b64u(&sealed))
    }

    /// Opens a ring sealed to `device`. Refused when it names another member or environment than asked.
    pub fn open(device: &DeviceKey, scope: &str, member_id: u64, sealed: &str) -> anyhow::Result<Self> {
        let bytes = Zeroizing::new(from_b64u(sealed)?);
        let plain = Zeroizing::new(device.box_secret().unseal(&bytes).map_err(|_| anyhow::anyhow!("the key could not be opened"))?);
        let ring = Self::import(&plain)?;
        anyhow::ensure!(ring.member_id == member_id && ring.scope == scope, "the key is for another account");
        Ok(ring)
    }

    /// For the device's own protected store (sealed there by the platform): epoch → key.
    pub fn export(&self) -> Zeroizing<Vec<u8>> {
        let sealed = Sealed {
            v: 1,
            member_id: self.member_id,
            scope: self.scope.clone(),
            keys: self.keys.iter().map(|(e, k)| SealedKey { epoch: *e, key: b64u(&k.0) }).collect(),
            id_key: b64u(&self.id_key.0),
            roster: self.roster.iter().copied().collect(),
        };
        let bytes = Zeroizing::new(serde_json::to_vec(&sealed).unwrap_or_default());
        let mut sealed = sealed;
        sealed.id_key.zeroize();
        bytes
    }

    pub fn import(bytes: &[u8]) -> anyhow::Result<Self> {
        let mut sealed: Sealed = serde_json::from_slice(bytes)?;
        let key = |text: &str| -> anyhow::Result<SyncKey> {
            let bytes = Zeroizing::new(from_b64u(text)?);
            Ok(SyncKey(bytes.as_slice().try_into().map_err(|_| anyhow::anyhow!("not a key"))?))
        };
        let mut keys = BTreeMap::new();
        for k in &sealed.keys {
            keys.insert(k.epoch, key(&k.key)?);
        }
        let id_key = key(&sealed.id_key);
        sealed.id_key.zeroize();
        anyhow::ensure!(sealed.v == 1 && !keys.is_empty(), "no key");
        Ok(Self { member_id: sealed.member_id, scope: std::mem::take(&mut sealed.scope), keys, id_key: id_key?, roster: sealed.roster.iter().copied().collect() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_sealed_to_a_device_opens_with_that_device_only_and_for_that_member_only() {
        let (a, b) = (DeviceKey::generate(), DeviceKey::generate());
        let ring = KeyRing::new("p", 42, 1);
        let sealed = ring.seal_to(&b.id()).unwrap();
        assert_eq!(KeyRing::open(&b, "p", 42, &sealed).unwrap(), ring);
        assert!(KeyRing::open(&a, "p", 42, &sealed).is_err());
        assert!(KeyRing::open(&b, "p", 43, &sealed).is_err());
        assert!(KeyRing::open(&b, "d", 42, &sealed).is_err());
        // The sealer's signature: verified for exactly what it covers.
        let sig = a.sign_envelope("p", 42, &b.id(), 1, &sealed);
        assert!(verify_envelope(&a.id(), "p", 42, &b.id(), 1, &sealed, &sig));
        assert!(!verify_envelope(&b.id(), "p", 42, &b.id(), 1, &sealed, &sig));
        assert!(!verify_envelope(&a.id(), "p", 42, &b.id(), 2, &sealed, &sig));
        assert!(!verify_envelope(&a.id(), "d", 42, &b.id(), 1, &sealed, &sig));
        assert!(!verify_envelope(&a.id(), "p", 42, &a.id(), 1, &sealed, &sig));
        // Two seals of the same ring differ (an ephemeral key each).
        assert_ne!(sealed, ring.seal_to(&b.id()).unwrap());
    }

    #[test]
    fn a_rotated_ring_keeps_earlier_epochs_up_to_four() {
        let mut ring = KeyRing::new("p", 1, 1);
        let first = ring.current().unwrap().clone();
        for _ in 0..5 {
            ring = ring.rotated();
        }
        assert_eq!(ring.epoch(), 6);
        assert!(ring.get(1).is_none() && ring.get(3).is_some());
        assert_ne!(ring.current().unwrap(), &first);
        assert_eq!(KeyRing::import(&ring.export()).unwrap(), ring);
    }

    #[test]
    fn a_device_key_survives_its_bytes_and_signs_what_the_server_checks() {
        let key = DeviceKey::generate();
        let again = DeviceKey::from_bytes(&key.to_bytes());
        assert_eq!(again.id(), key.id());
        let signature = from_b64u(&key.sign_session(7, "nonce")).unwrap();
        let verifying = ed25519_dalek::VerifyingKey::from_bytes(key.id().as_bytes()).unwrap();
        let message = format!("orbiters-device/1 session\n7\n{}\nnonce", key.id());
        verifying.verify_strict(message.as_bytes(), &ed25519_dalek::Signature::from_slice(&signature).unwrap()).unwrap();
        assert!(!format!("{key:?}").contains(&b64u(key.to_bytes().as_ref())));
    }

    #[test]
    fn a_weak_key_is_never_sealed_to() {
        // The identity point (small order).
        let mut identity = [0u8; 32];
        identity[0] = 1;
        assert!(KeyRing::new("p", 1, 1).seal_to(&DeviceId::from_bytes(identity)).is_err());
    }
}
