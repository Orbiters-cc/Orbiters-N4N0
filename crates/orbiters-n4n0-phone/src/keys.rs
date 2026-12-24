//! The key that seals what the phone keeps (My devices' files, VRChat's session): 32 bytes in a file, themselves sealed by
//! the phone's own key ([`Device::seal`]: the iPhone's Keychain, the Android Keystore), which is in no backup and on no
//! other device. A copy of the app's files opens nothing elsewhere.
//!
//! The rules are the computers' ([`orbiters_core::keystore`]): a key is added where there is none and never put over
//! another, and one that cannot be opened now is said so, never taken for a missing one.
//!
//! My devices' own key (Ed25519, also the direct link's identity) cannot live in the Secure Enclave or the Keystore's
//! hardware, which keep other kinds and never give them out: it is in a file this key seals.

use crate::bridge::Device;
use orbiters_core::keystore::{files, KeyHolder, Keyed, Kind, KeyStore, StoreError};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use zeroize::Zeroizing;

pub struct SealedKey {
    device: Arc<dyn Device>,
    path: PathBuf,
}

impl KeyHolder for SealedKey {
    fn kind(&self) -> Kind {
        if cfg!(target_os = "android") {
            Kind::AndroidKeystore
        } else {
            Kind::Keychain
        }
    }

    fn get(&self) -> Result<Option<Zeroizing<[u8; 32]>>, StoreError> {
        let sealed = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(StoreError::Refused(format!("the key's file: {e}"))),
        };
        let key = Zeroizing::new(self.device.unseal(sealed).ok_or_else(|| StoreError::Refused("the phone's key store did not open the key".into()))?);
        let key = <[u8; 32]>::try_from(&key[..]).map_err(|_| StoreError::Damaged("a key of another length".into()))?;
        Ok(Some(Zeroizing::new(key)))
    }

    fn add(&self, key: &[u8; 32]) -> Result<bool, StoreError> {
        let sealed = self.device.seal(key.to_vec()).ok_or_else(|| StoreError::Refused("the phone's key store did not seal the key".into()))?;
        // Only on a phone (and the Mac's tests); a Windows computer only compiles this crate.
        #[cfg(unix)]
        if let Some(dir) = self.path.parent() {
            files::private_dir(dir).map_err(|e| StoreError::Refused(format!("the key's folder: {e}")))?;
        }
        match files::write_new(&self.path, &sealed) {
            Ok(()) => Ok(true),
            // Another start made it first: that one is the key.
            Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(false),
            Err(e) => Err(StoreError::Refused(format!("the key's file: {e}"))),
        }
    }

    fn delete(&self) -> Result<(), StoreError> {
        match std::fs::remove_file(&self.path) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(StoreError::Refused(format!("the key's file: {e}"))),
            _ => Ok(()),
        }
    }
}

/// The phone's store, its key in `files`' `keys` folder.
pub fn store(device: Arc<dyn Device>, files: &Path) -> Arc<dyn KeyStore> {
    let dir = files.join("keys");
    Arc::new(Keyed::new(SealedKey { device, path: dir.join("phone.key") }).locked_by(dir.join(".phone-key.lock")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::tests::FakeDevice;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("n4n0-phone-keys-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn one_key_for_good_sealed_by_the_phone() {
        let d = folder("one");
        let phone = Arc::new(FakeDevice::new(7));
        let sealed = store(phone.clone(), &d).seal(b"made-up", b"session").unwrap();
        let on_disk = std::fs::read(d.join("keys/phone.key")).unwrap();
        assert_eq!(store(phone.clone(), &d).open(&sealed, b"session").unwrap(), b"made-up", "the next start has the same key");
        assert!(store(phone.clone(), &d).open(&sealed, b"another use").is_err());
        assert_eq!(std::fs::read(d.join("keys/phone.key")).unwrap(), on_disk);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_phone_that_cannot_open_the_key_says_so_and_makes_no_other() {
        let d = folder("other");
        let sealed = store(Arc::new(FakeDevice::new(7)), &d).seal(b"made-up", b"session").unwrap();
        let before = std::fs::read(d.join("keys/phone.key")).unwrap();
        // The app's files on another phone, whose own key is another.
        let other = store(Arc::new(FakeDevice::new(8)), &d);
        assert!(other.open(&sealed, b"session").is_err());
        assert!(other.seal(b"new", b"session").is_err(), "never a second key over the first");
        assert_eq!(std::fs::read(d.join("keys/phone.key")).unwrap(), before);
        // A phone whose key store refuses: nothing is written as it is.
        let e = folder("refuses");
        let locked = Arc::new(FakeDevice::new(7));
        locked.refuse.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(store(locked, &e).seal(b"made-up", b"session").is_err());
        assert!(!e.join("keys/phone.key").exists());
        for d in [d, e] {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}
