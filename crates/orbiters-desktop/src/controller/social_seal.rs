//! Orbiters messages' keys and sealing (batch 1204, contracts `Docs/n4n0-messages.md`): each app has its own X25519 key
//! pair; a message is sealed (libsodium's sealed box: `crypto_box_seal`) once for each app of its recipient, so Orbiters
//! carries boxes it cannot open. The secret key stays on this computer, sealed by the system's key store when there is one
//! (DPAPI on Windows, the keychain on a team-signed Mac, the Secret Service or a 0600 file on Linux), else in a file only this
//! user can read.
//!
//! What this does not protect against (said in the report and the contract): the server hands out the keys, so an operator
//! who rewrote one could read what is sealed to it afterwards; the keys never change, so a key stolen later opens what was
//! sealed to it and still waits on the server (30 days at most).

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;
use zeroize::Zeroizing;

/// What the sealed key file is told apart by (another label does not open it).
const LABEL: &[u8] = b"orbiters-messages-key/1";
/// The sealed key's file, and the plain one where no store exists.
const SEALED: &str = "key.sealed";
const PLAIN: &str = "key";

/// This app's message keys.
pub struct Keys {
    secret: crypto_box::SecretKey,
    /// The public key, standard base64 (44 characters): what the server hands to friends.
    pub public: String,
    /// The app's id: 22 characters of base64url of the public key's SHA-256.
    pub device: String,
}

impl Keys {
    pub fn from_secret(bytes: &[u8; 32]) -> Self {
        let secret = crypto_box::SecretKey::from(*bytes);
        let public_bytes = *secret.public_key().as_bytes();
        Self { secret, public: STANDARD.encode(public_bytes), device: device_id(&public_bytes) }
    }

    pub fn generate() -> Self {
        let mut bytes = Zeroizing::new([0u8; 32]);
        rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, bytes.as_mut());
        Self::from_secret(&bytes)
    }

    fn secret_bytes(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.secret.to_bytes())
    }

    /// The message a box sealed for this app holds; an error for anything else (another app's, damaged, not a message).
    pub fn open(&self, sealed_b64: &str) -> anyhow::Result<Plain> {
        let sealed = STANDARD.decode(sealed_b64.trim())?;
        let plain = Zeroizing::new(self.secret.unseal(&sealed).map_err(|_| anyhow::anyhow!("a message that is not for this app"))?); // i18n: not shown (the log)
        let message: Plain = serde_json::from_slice(&plain)?;
        anyhow::ensure!(message.v == 1, "a message of another version"); // i18n: not shown (the log)
        Ok(message)
    }
}

/// An app's id from its public key.
pub fn device_id(public: &[u8; 32]) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(public))[..22].to_string()
}

/// A friend as the messages' routes name them: lowercase hex `SHA-256("orbiters-messages:" + lowercase usr id)` (never the
/// calls' hash, nor the Social file's name).
pub fn friend_hash(id: &str) -> String {
    let digest = Sha256::digest(format!("orbiters-messages:{}", id.to_ascii_lowercase()).as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// What a box holds (the contract's sealed JSON).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plain {
    pub v: u8,
    pub from: String,
    pub to: String,
    pub text: String,
    /// RFC 3339.
    pub at: String,
    pub op: String,
}

/// `plain` sealed for the app whose public key is `key_b64`.
pub fn seal(key_b64: &str, plain: &Plain) -> anyhow::Result<String> {
    let bytes: [u8; 32] = STANDARD.decode(key_b64.trim())?.try_into().map_err(|_| anyhow::anyhow!("a key that is not 32 bytes"))?; // i18n: not shown (the log)
    let public = crypto_box::PublicKey::from(bytes);
    let json = Zeroizing::new(serde_json::to_vec(plain)?);
    let sealed = public.seal(&mut rand_core::OsRng, &json).map_err(|_| anyhow::anyhow!("the message could not be sealed"))?; // i18n: not shown (the log)
    Ok(STANDARD.encode(sealed))
}

/// A new message id: 22 random base64url characters (128 bits).
pub fn new_op() -> String {
    let mut bytes = [0u8; 16];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

#[derive(Serialize, Deserialize)]
struct Stored {
    secret: String,
}

/// This app's keys from `dir`, made the first time: sealed through `store` when there is one, else in a plain file of this
/// user's. A key that exists and cannot be opened now is an error (never replaced: what waits on the server would be lost).
pub fn load_or_make(store: Option<&dyn orbiters_core::keystore::KeyStore>, dir: &Path) -> anyhow::Result<Keys> {
    std::fs::create_dir_all(dir)?;
    let from = |stored: Stored| -> anyhow::Result<Keys> {
        let bytes: [u8; 32] = Zeroizing::new(STANDARD.decode(stored.secret)?).as_slice().try_into().map_err(|_| anyhow::anyhow!("a damaged message key"))?; // i18n: not shown (the log)
        Ok(Keys::from_secret(&bytes))
    };
    if let Some(store) = store {
        let path = dir.join(SEALED);
        if let Some((stored, _)) = orbiters_core::keystore::read::<Stored>(store, &path, LABEL)? {
            return from(stored);
        }
        let keys = Keys::generate();
        orbiters_core::keystore::write(store, &path, &Stored { secret: STANDARD.encode(*keys.secret_bytes()) }, LABEL, None)?;
        return Ok(keys);
    }
    let path = dir.join(PLAIN);
    match std::fs::read(&path) {
        Ok(bytes) => from(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let keys = Keys::generate();
            let json = Zeroizing::new(serde_json::to_vec(&Stored { secret: STANDARD.encode(*keys.secret_bytes()) })?);
            orbiters_core::keystore::files::write_new(&path, &json)?;
            Ok(keys)
        }
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of the test's own, removed after it.
    struct Scratch(std::path::PathBuf);
    impl Scratch {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!("orbiters-seal-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn plain(text: &str) -> Plain {
        Plain { v: 1, from: "usr_aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".into(), to: "usr_bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".into(), text: text.into(), at: "2026-12-04T10:00:00Z".into(), op: new_op() }
    }

    #[test]
    fn a_box_opens_only_with_its_app_s_key() {
        let (wren, finch) = (Keys::generate(), Keys::generate());
        let message = plain("See you at the lake 🌊");
        let sealed = seal(&wren.public, &message).unwrap();
        assert_eq!(wren.open(&sealed).unwrap(), message);
        assert!(finch.open(&sealed).is_err(), "another app's key opens nothing");
        assert!(!sealed.contains("lake"), "the text is not in the box in the clear");
        let mut bytes = STANDARD.decode(&sealed).unwrap();
        bytes[60] ^= 1;
        assert!(wren.open(&STANDARD.encode(bytes)).is_err(), "a changed box opens nothing");
    }

    #[test]
    fn ids_and_hashes_follow_the_contract() {
        let keys = Keys::from_secret(&[7u8; 32]);
        assert_eq!(keys.public.len(), 44);
        assert_eq!(keys.device.len(), 22);
        assert!(keys.device.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        assert_eq!(Keys::from_secret(&[7u8; 32]).device, keys.device, "the same key, the same id");
        // The server's own: SHA-256 of "orbiters-messages:" + the lowercase id (services/n4n0/messages/directory.js).
        assert_eq!(friend_hash("usr_AAAA"), friend_hash("usr_aaaa"));
        assert_eq!(friend_hash("usr_x"), "72751cdd7ae85d5451aa90dfff0b6768012ed402f6422159c8ba506919dea71a", "Node's crypto gives the same");
        assert_ne!(friend_hash("usr_x"), orbiters_core::vrchat_accounts::friend_hash("usr_x"), "never the calls' hash");
        let op = new_op();
        assert_eq!(op.len(), 22);
        assert_ne!(op, new_op());
    }

    #[test]
    fn the_key_is_made_once_and_read_back_sealed_or_plain() {
        let dir = Scratch::new();
        let store: std::sync::Arc<dyn orbiters_core::keystore::KeyStore> = std::sync::Arc::new(orbiters_core::keystore::Keyed::new(orbiters_core::keystore::MemoryHolder::default()));
        let first = load_or_make(Some(store.as_ref()), dir.path()).unwrap();
        let again = load_or_make(Some(store.as_ref()), dir.path()).unwrap();
        assert_eq!(first.device, again.device, "the same app after a restart");
        assert!(!std::fs::read(dir.path().join(SEALED)).unwrap().windows(first.public.len()).any(|w| w == first.public.as_bytes()));
        let plain_dir = Scratch::new();
        let a = load_or_make(None, plain_dir.path()).unwrap();
        assert_eq!(load_or_make(None, plain_dir.path()).unwrap().device, a.device);
        std::fs::write(plain_dir.path().join(PLAIN), b"damaged").unwrap();
        assert!(load_or_make(None, plain_dir.path()).is_err(), "never replaced by a new key");
    }
}
