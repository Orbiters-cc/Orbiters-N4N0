//! The device key (Ed25519) and the member's sync key ring.
//!
//! A ring holds the current sync key and up to [`KEPT_EPOCHS`] - 1 earlier ones, so items still sealed under an older epoch can be
//! read and written again under the current one. A ring travels only sealed to one device: libsodium's sealed box to the X25519
//! key of that device's Ed25519 key (Edwards to Montgomery for the public half, the signing key's scalar for the secret half).

use crate::ids::{b64u, from_b64u, DeviceId};
use ed25519_dalek::{Signer, SigningKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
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

    fn box_secret(&self) -> crypto_box::SecretKey {
        crypto_box::SecretKey::from(*Zeroizing::new(self.0.to_scalar_bytes()))
    }
}

impl std::fmt::Debug for DeviceKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DeviceKey({})", self.id())
    }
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRing {
    pub member_id: u64,
    keys: BTreeMap<u32, SyncKey>,
    id_key: SyncKey,
}

#[derive(Serialize, Deserialize)]
struct Sealed {
    v: u32,
    member_id: u64,
    keys: Vec<SealedKey>,
    id_key: String,
}

#[derive(Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
struct SealedKey {
    #[zeroize(skip)]
    epoch: u32,
    key: String,
}

impl KeyRing {
    /// A ring of one new key at `epoch` (a first device, or "Start over").
    pub fn new(member_id: u64, epoch: u32) -> Self {
        Self { member_id, keys: BTreeMap::from([(epoch, SyncKey::generate())]), id_key: SyncKey::generate() }
    }

    /// The ring with a new key for the next epoch (a device was removed); the oldest go past [`KEPT_EPOCHS`].
    pub fn rotated(&self) -> Self {
        let mut keys = self.keys.clone();
        keys.insert(self.epoch() + 1, SyncKey::generate());
        while keys.len() > KEPT_EPOCHS {
            keys.pop_first();
        }
        Self { member_id: self.member_id, keys, id_key: self.id_key.clone() }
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

    /// Opens a ring sealed to `device`. Refused when it names another member than `member_id`.
    pub fn open(device: &DeviceKey, member_id: u64, sealed: &str) -> anyhow::Result<Self> {
        let bytes = from_b64u(sealed)?;
        let plain = Zeroizing::new(device.box_secret().unseal(&bytes).map_err(|_| anyhow::anyhow!("the key could not be opened"))?);
        let ring = Self::import(&plain)?;
        anyhow::ensure!(ring.member_id == member_id, "the key is for another account");
        Ok(ring)
    }

    /// For the device's own protected store (sealed there by the platform): epoch → key.
    pub fn export(&self) -> Zeroizing<Vec<u8>> {
        let sealed = Sealed { v: 1, member_id: self.member_id, keys: self.keys.iter().map(|(e, k)| SealedKey { epoch: *e, key: b64u(&k.0) }).collect(), id_key: b64u(&self.id_key.0) };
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
        Ok(Self { member_id: sealed.member_id, keys, id_key: id_key? })
    }
}

/// The six digits both devices show before one approves the other: from the approving device's key and the new device's.
pub fn pairing_code(approver: &DeviceId, new: &DeviceId) -> String {
    let mut hash = Sha256::new();
    hash.update(b"orbiters-device-code/1\0");
    hash.update(approver.as_bytes());
    hash.update(new.as_bytes());
    let digest = hash.finalize();
    let n = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]) % 1_000_000;
    format!("{n:06}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_sealed_to_a_device_opens_with_that_device_only_and_for_that_member_only() {
        let (a, b) = (DeviceKey::generate(), DeviceKey::generate());
        let ring = KeyRing::new(42, 1);
        let sealed = ring.seal_to(&b.id()).unwrap();
        assert_eq!(KeyRing::open(&b, 42, &sealed).unwrap(), ring);
        assert!(KeyRing::open(&a, 42, &sealed).is_err());
        assert!(KeyRing::open(&b, 43, &sealed).is_err());
        // Two seals of the same ring differ (an ephemeral key each).
        assert_ne!(sealed, ring.seal_to(&b.id()).unwrap());
    }

    #[test]
    fn a_rotated_ring_keeps_earlier_epochs_up_to_four() {
        let mut ring = KeyRing::new(1, 1);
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
    fn the_pairing_code_is_six_digits_and_depends_on_both_keys_in_order() {
        let (a, b, c) = (DeviceKey::generate().id(), DeviceKey::generate().id(), DeviceKey::generate().id());
        let code = pairing_code(&a, &b);
        assert_eq!(code.len(), 6);
        assert!(code.chars().all(|c| c.is_ascii_digit()));
        assert_eq!(code, pairing_code(&a, &b));
        assert_ne!(code, pairing_code(&a, &c));
        // Fixed vector: the server-independent formula of the contract.
        let zero = DeviceId::from_bytes([0; 32]);
        let one = DeviceId::from_bytes([1; 32]);
        let mut h = Sha256::new();
        h.update(b"orbiters-device-code/1\0");
        h.update([0u8; 32]);
        h.update([1u8; 32]);
        let d = h.finalize();
        assert_eq!(pairing_code(&zero, &one), format!("{:06}", u32::from_be_bytes([d[0], d[1], d[2], d[3]]) % 1_000_000));
    }

    #[test]
    fn a_weak_key_is_never_sealed_to() {
        // The identity point (small order).
        let mut identity = [0u8; 32];
        identity[0] = 1;
        assert!(KeyRing::new(1, 1).seal_to(&DeviceId::from_bytes(identity)).is_err());
    }
}
