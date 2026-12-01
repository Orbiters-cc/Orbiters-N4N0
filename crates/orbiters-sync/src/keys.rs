//! The device key (Ed25519) and the member's sync keys: one key per epoch, kept forever (DESIGN-V2 §3). A ring travels only
//! sealed to one device: libsodium's sealed box to the X25519 key of that device's Ed25519 key.

use crate::ids::{b64u, from_b64u, DeviceId};
use ed25519_dalek::{Signer, SigningKey};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

pub type Sig = [u8; 64];

#[cfg(any(test, feature = "fake"))]
thread_local! {
    static SEEDED: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// Tests only: this thread's random bytes come from `seed` (SplitMix64) until `None`, so a model run replays exactly.
#[cfg(any(test, feature = "fake"))]
pub fn seed_for_tests(seed: Option<u64>) {
    SEEDED.with(|s| s.set(seed));
}

/// 32 random bytes from the operating system.
pub fn random32() -> Zeroizing<[u8; 32]> {
    let mut bytes = Zeroizing::new([0u8; 32]);
    #[cfg(any(test, feature = "fake"))]
    if let Some(mut x) = SEEDED.with(|s| s.get()) {
        for chunk in bytes.chunks_mut(8) {
            x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = x;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            chunk.copy_from_slice(&(z ^ (z >> 31)).to_le_bytes());
        }
        SEEDED.with(|s| s.set(Some(x)));
        return bytes;
    }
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

    /// A signature over bytes the caller encoded with their domain ([`crate::enc::Enc`]).
    pub fn sign(&self, message: &[u8]) -> Sig {
        self.0.sign(message).to_bytes()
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

/// Whether `sig` is `signer`'s over `message` (strict Ed25519; small-order keys refused).
pub fn verify(signer: &DeviceId, message: &[u8], sig: &Sig) -> bool {
    let Ok(key) = ed25519_dalek::VerifyingKey::from_bytes(signer.as_bytes()) else { return false };
    !key.is_weak() && key.verify_strict(message, &ed25519_dalek::Signature::from_bytes(sig)).is_ok()
}

/// The X25519 public key a device's id seals to. `None` for bytes that are no Ed25519 point or a weak one.
fn box_public(id: &DeviceId) -> Option<crypto_box::PublicKey> {
    let key = ed25519_dalek::VerifyingKey::from_bytes(id.as_bytes()).ok()?;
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

/// Every epoch's key, epoch = index. Never shortened.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ring {
    keys: Vec<SyncKey>,
}

#[derive(Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
struct SealedRing {
    v: u32,
    keys: Vec<String>,
}

impl Ring {
    /// A ring of one new key (epoch 0: a genesis).
    pub fn first() -> Self {
        Self { keys: vec![SyncKey::generate()] }
    }

    /// The same ring with a new key for the next epoch.
    pub fn next(&self) -> Self {
        let mut keys = self.keys.clone();
        keys.push(SyncKey::generate());
        Self { keys }
    }

    /// The current epoch (the newest key's), or `None` for an empty ring.
    /// The commitment to this ring's newest key, for the log entry that starts its epoch (A9).
    pub fn commit(&self, ctx: &crate::log::Ctx) -> crate::enc::Hash {
        let e = self.epoch().unwrap_or(0);
        self.get(e).map(|k| crate::log::key_commit(ctx, e, k)).unwrap_or([0; 32])
    }

    pub fn epoch(&self) -> Option<u32> {
        self.keys.len().checked_sub(1).map(|e| e as u32)
    }

    pub fn get(&self, epoch: u32) -> Option<&SyncKey> {
        self.keys.get(epoch as usize)
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Whether `other` agrees with this ring on every epoch both hold (a ring is never rewritten).
    pub fn agrees(&self, other: &Ring) -> bool {
        self.keys.iter().zip(&other.keys).all(|(a, b)| a == b)
    }

    pub fn export(&self) -> Zeroizing<Vec<u8>> {
        let sealed = SealedRing { v: 2, keys: self.keys.iter().map(|k| b64u(&k.0)).collect() };
        Zeroizing::new(serde_json::to_vec(&sealed).unwrap_or_default())
    }

    pub fn import(bytes: &[u8]) -> anyhow::Result<Self> {
        let sealed: SealedRing = serde_json::from_slice(bytes)?;
        anyhow::ensure!(sealed.v == 2, "not a ring of this version");
        let mut keys = Vec::new();
        for k in &sealed.keys {
            let b = Zeroizing::new(from_b64u(k)?);
            keys.push(SyncKey(b.as_slice().try_into().map_err(|_| anyhow::anyhow!("not a key"))?));
        }
        Ok(Self { keys })
    }

    /// Sealed to `to` (a sealed box only that device opens).
    pub fn seal_to(&self, to: &DeviceId) -> anyhow::Result<Vec<u8>> {
        let public = box_public(to).ok_or_else(|| anyhow::anyhow!("not a device key"))?;
        public.seal(&mut rand_core::OsRng, &self.export()).map_err(|_| anyhow::anyhow!("the keys could not be sealed"))
    }

    /// Opens a ring sealed to `device`.
    pub fn open(device: &DeviceKey, sealed: &[u8]) -> anyhow::Result<Self> {
        let plain = Zeroizing::new(device.box_secret().unseal(sealed).map_err(|_| anyhow::anyhow!("the keys could not be opened"))?);
        Self::import(&plain)
    }
}

/// The binding an application payload is sealed with: its domain and the associated data the caller gives.
fn payload_binding(domain: &str, aad: &[u8]) -> crate::enc::Hash {
    crate::enc::sha256(&crate::enc::Enc::new("orbiters-app-payload/1").str(domain).bytes(aad).done())
}

/// An application payload (stream S's request, DESIGN-V2 A38): `plain` sealed to one member device's key — the construction
/// the key envelopes use, a libsodium sealed box to the X25519 form of its Ed25519 key — bound to `domain` (the application's
/// own name, e.g. "orbiters-vrchat-handover/1") and to `aad` (what the caller binds it to: environment, member, giver, asker, a
/// nonce...). Only that device opens it, and only with the same domain and associated data. It keeps the payload secret and
/// tied to its context; it does not prove who sealed it (sign with [`DeviceKey::sign`] when that matters).
pub fn seal_payload(to: &DeviceId, domain: &str, aad: &[u8], plain: &[u8]) -> anyhow::Result<Vec<u8>> {
    let public = box_public(to).ok_or_else(|| anyhow::anyhow!("not a device key"))?;
    let mut bound = Zeroizing::new(Vec::with_capacity(32 + plain.len()));
    bound.extend_from_slice(&payload_binding(domain, aad));
    bound.extend_from_slice(plain);
    public.seal(&mut rand_core::OsRng, &bound).map_err(|_| anyhow::anyhow!("the payload could not be sealed"))
}

/// Opens a payload sealed to `device` with [`seal_payload`], for the same `domain` and `aad` only.
pub fn open_payload(device: &DeviceKey, domain: &str, aad: &[u8], sealed: &[u8]) -> anyhow::Result<Zeroizing<Vec<u8>>> {
    let bound = Zeroizing::new(device.box_secret().unseal(sealed).map_err(|_| anyhow::anyhow!("the payload could not be opened"))?);
    let expected = payload_binding(domain, aad);
    anyhow::ensure!(bound.len() >= 32, "the payload could not be opened");
    // Compared without an early exit.
    let differs = bound[..32].iter().zip(expected.iter()).fold(0u8, |acc, (a, b)| acc | (a ^ b));
    anyhow::ensure!(differs == 0, "the payload is not for this use");
    Ok(Zeroizing::new(bound[32..].to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_payload_opens_for_its_device_domain_and_associated_data_only() {
        let (a, b) = (DeviceKey::generate(), DeviceKey::generate());
        let sealed = seal_payload(&b.id(), "orbiters-test/1", b"giver,asker,nonce", b"cookies").unwrap();
        assert_eq!(open_payload(&b, "orbiters-test/1", b"giver,asker,nonce", &sealed).unwrap().as_slice(), b"cookies");
        assert!(open_payload(&a, "orbiters-test/1", b"giver,asker,nonce", &sealed).is_err(), "another device");
        assert!(open_payload(&b, "orbiters-other/1", b"giver,asker,nonce", &sealed).is_err(), "another domain");
        assert!(open_payload(&b, "orbiters-test/1", b"giver,asker,other", &sealed).is_err(), "another context");
        assert!(Ring::open(&b, &sealed).is_err(), "never a key ring");
    }

    #[test]
    fn a_ring_sealed_to_a_device_opens_with_that_device_only() {
        let (a, b) = (DeviceKey::generate(), DeviceKey::generate());
        let ring = Ring::first().next();
        let sealed = ring.seal_to(&b.id()).unwrap();
        assert_eq!(Ring::open(&b, &sealed).unwrap(), ring);
        assert!(Ring::open(&a, &sealed).is_err());
        assert_eq!(ring.epoch(), Some(1));
        assert!(ring.agrees(&Ring::import(&ring.export()).unwrap()));
        assert!(!ring.agrees(&Ring::first()));
    }

    #[test]
    fn signatures_verify_for_their_signer_and_bytes_only() {
        let k = DeviceKey::generate();
        let sig = k.sign(b"x");
        assert!(verify(&k.id(), b"x", &sig));
        assert!(!verify(&k.id(), b"y", &sig));
        assert!(!verify(&DeviceKey::generate().id(), b"x", &sig));
        let mut identity = [0u8; 32];
        identity[0] = 1;
        assert!(Ring::first().seal_to(&DeviceId::from_bytes(identity)).is_err());
        assert!(!format!("{k:?}").contains(&b64u(k.to_bytes().as_ref())));
    }
}
