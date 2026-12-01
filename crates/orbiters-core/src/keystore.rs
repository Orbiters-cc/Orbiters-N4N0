//! Where My devices keeps its secrets (the device key, the account's sync keys, its journal): one [`KeyStore`] per system,
//! the same trait everywhere, so that the devices' files are sealed the same way whatever keeps the key.
//!
//! | Store | Where the secret is | Protects against | Does not protect against |
//! |---|---|---|---|
//! | [`Dpapi`] (Windows) | DPAPI, under the Windows user's login secret | other Windows users; a disk read elsewhere (the key is derived from the user's password) | any program running as the same user; an administrator who resets the password with the right tools |
//! | Keychain (Mac) | an item of the login keychain whose access list names this app's signature | other users; a disk read elsewhere (the keychain is encrypted under the login password); other programs of the same user (the keychain asks the person first) | a person who clicks "Always Allow" for another program; root; malware that can drive the person's session |
//! | Secret Service (Linux) | the default collection of GNOME Keyring / KWallet / KeePassXC | other users; a disk read elsewhere while the collection is locked (encrypted under the login password) | every program of the same user on the session bus while it is unlocked (no access list per program); root |
//! | [`FileHolder`] (Linux without a Secret Service: a headless Raspberry Pi) | a 0600 file beside the settings | other non-root users of the computer | any program of the same user; root; a disk read elsewhere (unless the disk itself is encrypted) |
//! | [`MemoryHolder`] (tests) | memory | nothing: tests only | everything |
//!
//! Keychain, Secret Service and the file keep a 32-byte key; what is sealed with it is AES-256-GCM with the caller's label as
//! associated data (another label does not open it), as DPAPI's entropy. A key is ADDED, never set over another (two
//! processes making the first one at once end with one key), and a key that cannot be read now is an error, never "none":
//! a new key over an existing one would lose what was sealed.
//!
//! A sealed file names the store that sealed it (its first line): a file sealed by one store is never opened, nor replaced,
//! by another one (a Linux computer whose Secret Service is missing one day does not fall back to a new file key and lose
//! the devices; the choice is kept in [`STORE_FILE`]).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

/// Which kind of store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dpapi,
    Keychain,
    SecretService,
    File,
    Memory,
}

impl Kind {
    /// Its name in a sealed file's first line and in [`STORE_FILE`].
    pub fn name(self) -> &'static str {
        match self {
            Kind::Dpapi => "dpapi",
            Kind::Keychain => "keychain",
            Kind::SecretService => "secret-service",
            Kind::File => "file",
            Kind::Memory => "memory",
        }
    }

    pub fn from_name(name: &str) -> Option<Kind> {
        [Kind::Dpapi, Kind::Keychain, Kind::SecretService, Kind::File, Kind::Memory].into_iter().find(|k| k.name() == name.trim())
    }
}

/// Why a store gave nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// There is no such store here (no session bus, no keychain for this build): another may be chosen, when nothing was
    /// ever kept in this one.
    Unavailable(String),
    /// It is there and locked (the screen, a keyring not unlocked yet): asked again later, never replaced.
    Locked(String),
    /// The person or the system said no.
    Refused(String),
    /// What it holds cannot be used (another length, sealed by another store, tampered with).
    Damaged(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // i18n: not shown (the log: these reach the person as "could not be read", in their language)
        match self {
            StoreError::Unavailable(m) => write!(f, "no store: {m}"),
            StoreError::Locked(m) => write!(f, "locked: {m}"),
            StoreError::Refused(m) => write!(f, "refused: {m}"),
            StoreError::Damaged(m) => write!(f, "damaged: {m}"),
        }
    }
}

impl std::error::Error for StoreError {}

/// Seals small secrets for this user of this computer, `label` telling one use from another.
pub trait KeyStore: Send + Sync {
    fn kind(&self) -> Kind;
    fn seal(&self, plain: &[u8], label: &[u8]) -> Result<Vec<u8>, StoreError>;
    fn open(&self, sealed: &[u8], label: &[u8]) -> Result<Vec<u8>, StoreError>;
}

/// A 32-byte key kept by something: the keychain, the Secret Service, a file, memory.
pub trait KeyHolder: Send + Sync {
    fn kind(&self) -> Kind;
    /// The key: `Ok(None)` when there is none.
    fn get(&self) -> Result<Option<Zeroizing<[u8; 32]>>, StoreError>;
    /// Adds `key` where there is none: `Ok(false)` when there was one already (another process's: it is the key).
    fn add(&self, key: &[u8; 32]) -> Result<bool, StoreError>;
    /// Removes the key (tests, and a throwaway store after its round trip).
    fn delete(&self) -> Result<(), StoreError>;
}

/// A [`KeyStore`] from a [`KeyHolder`]: the key read once per run (a refusal is not kept), made when there is none.
pub struct Keyed<H: KeyHolder> {
    holder: H,
    key: Mutex<Option<Zeroizing<[u8; 32]>>>,
}

impl<H: KeyHolder> Keyed<H> {
    pub fn new(holder: H) -> Self {
        Self { holder, key: Mutex::new(None) }
    }

    pub fn holder(&self) -> &H {
        &self.holder
    }

    /// The key, made and added when there is none (add-only: the first process's is everyone's).
    fn key(&self, make: bool) -> Result<Zeroizing<[u8; 32]>, StoreError> {
        let mut kept = self.key.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(key) = kept.as_ref() {
            return Ok(key.clone());
        }
        let key = match self.holder.get()? {
            Some(key) => key,
            None if !make => return Err(StoreError::Damaged("no key: nothing sealed here can be opened".into())), // i18n: not shown (the log)
            None => {
                let mut fresh = Zeroizing::new([0u8; 32]);
                random(&mut fresh[..])?;
                // Added, or another process made it first: whichever is there now is the key.
                self.holder.add(&fresh)?;
                self.holder.get()?.ok_or_else(|| StoreError::Locked("the key was added and is not there yet".into()))? // i18n: not shown (the log)
            }
        };
        *kept = Some(key.clone());
        Ok(key)
    }
}

impl<H: KeyHolder> KeyStore for Keyed<H> {
    fn kind(&self) -> Kind {
        self.holder.kind()
    }

    fn seal(&self, plain: &[u8], label: &[u8]) -> Result<Vec<u8>, StoreError> {
        aead::seal(&*self.key(true)?, plain, label)
    }

    fn open(&self, sealed: &[u8], label: &[u8]) -> Result<Vec<u8>, StoreError> {
        aead::open(&*self.key(false)?, sealed, label)
    }
}

fn random(out: &mut [u8]) -> Result<(), StoreError> {
    use ring::rand::{SecureRandom, SystemRandom};
    SystemRandom::new().fill(out).map_err(|_| StoreError::Refused("no random numbers".into())) // i18n: not shown (the log)
}

/// AES-256-GCM: a fresh nonce, then the text and its tag; the label is the associated data.
mod aead {
    use super::StoreError;
    use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};

    fn cipher(key: &[u8; 32]) -> Result<LessSafeKey, StoreError> {
        Ok(LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).map_err(|_| StoreError::Damaged("not a key".into()))?)) // i18n: not shown (the log)
    }

    pub(super) fn seal(key: &[u8; 32], data: &[u8], label: &[u8]) -> Result<Vec<u8>, StoreError> {
        let mut nonce = [0u8; NONCE_LEN];
        super::random(&mut nonce)?;
        let mut sealed = data.to_vec();
        cipher(key)?
            .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(label), &mut sealed)
            .map_err(|_| StoreError::Damaged("sealing failed".into()))?; // i18n: not shown (the log)
        let mut out = nonce.to_vec();
        out.append(&mut sealed);
        Ok(out)
    }

    pub(super) fn open(key: &[u8; 32], sealed: &[u8], label: &[u8]) -> Result<Vec<u8>, StoreError> {
        if sealed.len() < NONCE_LEN {
            return Err(StoreError::Damaged("too short to be sealed".into())); // i18n: not shown (the log)
        }
        let (nonce, text) = sealed.split_at(NONCE_LEN);
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| StoreError::Damaged("not a nonce".into()))?; // i18n: not shown (the log)
        let mut text = text.to_vec();
        let plain = cipher(key)?.open_in_place(nonce, Aad::from(label), &mut text).map_err(|_| StoreError::Damaged("not sealed for this use by this store".into()))?.len(); // i18n: not shown (the log)
        text.truncate(plain);
        Ok(text)
    }
}

// ---- The holders ------------------------------------------------------------------------------------------------------------

/// Tests' key holder: a key in memory, which can be made locked or absent.
#[derive(Default)]
pub struct MemoryHolder {
    key: Mutex<Option<[u8; 32]>>,
    /// Locked: every call answers [`StoreError::Locked`].
    pub locked: std::sync::atomic::AtomicBool,
    /// Gone (the store is not there): every call answers [`StoreError::Unavailable`].
    pub gone: std::sync::atomic::AtomicBool,
}

impl MemoryHolder {
    fn check(&self) -> Result<(), StoreError> {
        use std::sync::atomic::Ordering::SeqCst;
        if self.gone.load(SeqCst) {
            return Err(StoreError::Unavailable("gone (test)".into())); // i18n: not shown (a test's)
        }
        if self.locked.load(SeqCst) {
            return Err(StoreError::Locked("locked (test)".into())); // i18n: not shown (a test's)
        }
        Ok(())
    }
}

impl KeyHolder for MemoryHolder {
    fn kind(&self) -> Kind {
        Kind::Memory
    }

    fn get(&self) -> Result<Option<Zeroizing<[u8; 32]>>, StoreError> {
        self.check()?;
        Ok(self.key.lock().unwrap_or_else(|e| e.into_inner()).map(Zeroizing::new))
    }

    fn add(&self, key: &[u8; 32]) -> Result<bool, StoreError> {
        self.check()?;
        let mut kept = self.key.lock().unwrap_or_else(|e| e.into_inner());
        if kept.is_some() {
            return Ok(false);
        }
        *kept = Some(*key);
        Ok(true)
    }

    fn delete(&self) -> Result<(), StoreError> {
        self.check()?;
        *self.key.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Ok(())
    }
}

/// A key in a file only the person can read (0600 on Unix; on Windows, tests only, the folder's own rights): added whole
/// through a file of its own linked to the name (never over another process's key).
pub struct FileHolder {
    pub path: PathBuf,
}

impl KeyHolder for FileHolder {
    fn kind(&self) -> Kind {
        Kind::File
    }

    fn get(&self) -> Result<Option<Zeroizing<[u8; 32]>>, StoreError> {
        match std::fs::read(&self.path) {
            Ok(bytes) => {
                let bytes = Zeroizing::new(bytes);
                let key = <[u8; 32]>::try_from(bytes.as_slice()).map_err(|_| StoreError::Damaged(format!("{} is not a key", self.path.display())))?; // i18n: not shown (the log)
                Ok(Some(Zeroizing::new(key)))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(StoreError::Locked(format!("{}: {e}", self.path.display()))), // i18n: not shown (the log)
        }
    }

    fn add(&self, key: &[u8; 32]) -> Result<bool, StoreError> {
        use std::io::Write as _;
        let io = |e: std::io::Error| StoreError::Locked(format!("{}: {e}", self.path.display())); // i18n: not shown (the log)
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let name = self.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let made = self.path.with_file_name(format!(".{name}.{}.{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let written = options.open(&made).and_then(|mut f| {
            f.write_all(key)?;
            f.sync_all()
        });
        let published = written.and_then(|()| std::fs::hard_link(&made, &self.path));
        let _ = std::fs::remove_file(&made);
        match published {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            Err(e) => Err(io(e)),
        }
    }

    fn delete(&self) -> Result<(), StoreError> {
        match std::fs::remove_file(&self.path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(StoreError::Locked(format!("{}: {e}", self.path.display()))), // i18n: not shown (the log)
            _ => Ok(()),
        }
    }
}

/// Windows' DPAPI as a store: no key of ours, the system seals.
#[cfg(windows)]
pub struct Dpapi;

#[cfg(windows)]
impl KeyStore for Dpapi {
    fn kind(&self) -> Kind {
        Kind::Dpapi
    }

    fn seal(&self, plain: &[u8], label: &[u8]) -> Result<Vec<u8>, StoreError> {
        crate::dpapi::crypt(plain, label, true).map_err(|e| StoreError::Refused(format!("{e:#}")))
    }

    fn open(&self, sealed: &[u8], label: &[u8]) -> Result<Vec<u8>, StoreError> {
        crate::dpapi::crypt(sealed, label, false).map_err(|e| StoreError::Damaged(format!("{e:#}")))
    }
}

#[cfg(target_os = "macos")]
pub use mac::KeychainHolder;

#[cfg(target_os = "macos")]
mod mac {
    use super::{Kind, KeyHolder, StoreError};
    use security_framework::os::macos::keychain::SecKeychain;
    use zeroize::Zeroizing;

    /// The keychain's "item not found", "already there" and "interaction not allowed" (locked, no question possible).
    const NOT_FOUND: i32 = -25300;
    const DUPLICATE: i32 = -25299;
    const LOCKED: i32 = -25308;
    const USER_CANCELED: i32 = -128;
    const AUTH_FAILED: i32 = -25293;

    /// A key as a generic password of the login keychain (or of the keychain file `path`, a throwaway one for a test's round
    /// trip, unlocked with its own password).
    pub struct KeychainHolder {
        pub service: String,
        pub account: String,
        pub file: Option<(std::path::PathBuf, String)>,
    }

    impl KeychainHolder {
        fn keychain(&self) -> Result<SecKeychain, StoreError> {
            match &self.file {
                Some((path, password)) => {
                    let mut k = SecKeychain::open(path).map_err(|e| StoreError::Unavailable(format!("{}: {e}", path.display())))?; // i18n: not shown (the log)
                    k.unlock(Some(password)).map_err(refused)?;
                    Ok(k)
                }
                None => SecKeychain::default().map_err(|e| StoreError::Unavailable(format!("{e}"))), // i18n: not shown (the log)
            }
        }
    }

    fn refused(e: security_framework::base::Error) -> StoreError {
        let m = format!("the keychain: {e}"); // i18n: not shown (the log)
        match e.code() {
            LOCKED => StoreError::Locked(m),
            USER_CANCELED | AUTH_FAILED => StoreError::Refused(m),
            _ => StoreError::Unavailable(m),
        }
    }

    impl KeyHolder for KeychainHolder {
        fn kind(&self) -> Kind {
            Kind::Keychain
        }

        fn get(&self) -> Result<Option<Zeroizing<[u8; 32]>>, StoreError> {
            match self.keychain()?.find_generic_password(&self.service, &self.account) {
                Ok((password, _item)) => {
                    let key = <[u8; 32]>::try_from(&password[..]).map_err(|_| StoreError::Damaged("the keychain holds a key of another length".into()))?; // i18n: not shown (the log)
                    Ok(Some(Zeroizing::new(key)))
                }
                Err(e) if e.code() == NOT_FOUND => Ok(None),
                Err(e) => Err(refused(e)),
            }
        }

        fn add(&self, key: &[u8; 32]) -> Result<bool, StoreError> {
            match self.keychain()?.add_generic_password(&self.service, &self.account, key) {
                Ok(()) => Ok(true),
                Err(e) if e.code() == DUPLICATE => Ok(false),
                Err(e) => Err(refused(e)),
            }
        }

        fn delete(&self) -> Result<(), StoreError> {
            match self.keychain()?.find_generic_password(&self.service, &self.account) {
                Ok((_, item)) => {
                    item.delete();
                    Ok(())
                }
                Err(e) if e.code() == NOT_FOUND => Ok(()),
                Err(e) => Err(refused(e)),
            }
        }
    }
}

#[cfg(target_os = "linux")]
pub use linux::SecretServiceHolder;

#[cfg(target_os = "linux")]
mod linux {
    use super::{Kind, KeyHolder, StoreError};
    use std::collections::HashMap;
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
    use zeroize::Zeroizing;

    const DEST: &str = "org.freedesktop.secrets";
    const SERVICE_PATH: &str = "/org/freedesktop/secrets";
    const SERVICE: &str = "org.freedesktop.Secret.Service";
    const COLLECTION: &str = "org.freedesktop.Secret.Collection";
    const ITEM: &str = "org.freedesktop.Secret.Item";
    const PROMPT: &str = "org.freedesktop.Secret.Prompt";

    /// A key as an item of the Secret Service's default collection, found by its attributes (the application, the use, and
    /// which settings folder it belongs to: a test's never meets the app's).
    pub struct SecretServiceHolder {
        pub attributes: Vec<(String, String)>,
        pub label: String,
        /// Whether the keyring may show its unlock question (a desktop session: yes; over SSH: no, it is `Locked`).
        pub may_prompt: bool,
    }

    type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

    fn unavailable(e: impl std::fmt::Display) -> StoreError {
        StoreError::Unavailable(format!("the Secret Service: {e}")) // i18n: not shown (the log)
    }

    fn none_path(p: &ObjectPath<'_>) -> bool {
        p.as_str() == "/"
    }

    impl SecretServiceHolder {
        fn attrs(&self) -> HashMap<&str, &str> {
            self.attributes.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
        }

        fn connect(&self) -> Result<(Connection, OwnedObjectPath), StoreError> {
            let conn = Connection::session().map_err(unavailable)?;
            let service = Proxy::new(&conn, DEST, SERVICE_PATH, SERVICE).map_err(unavailable)?;
            // "plain": the secret crosses the session bus, which only this user's programs reach, as it is.
            let (_, session): (OwnedValue, OwnedObjectPath) = service.call("OpenSession", &("plain", Value::from(""))).map_err(unavailable)?;
            Ok((conn, session))
        }

        /// Unlocks `paths` (an item or a collection): asking the person when allowed, else `Locked`.
        fn unlock(&self, conn: &Connection, paths: Vec<OwnedObjectPath>) -> Result<(), StoreError> {
            let service = Proxy::new(conn, DEST, SERVICE_PATH, SERVICE).map_err(unavailable)?;
            let (_, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = service.call("Unlock", &(paths,)).map_err(unavailable)?;
            if none_path(&prompt) {
                return Ok(());
            }
            if !self.may_prompt {
                return Err(StoreError::Locked("the keyring is locked and no question can be asked here".into())); // i18n: not shown (the log)
            }
            self.prompt(conn, prompt)
        }

        /// Shows the keyring's own question and waits for its answer (two minutes at most).
        fn prompt(&self, conn: &Connection, path: OwnedObjectPath) -> Result<(), StoreError> {
            let prompt = Proxy::new(conn, DEST, path, PROMPT).map_err(unavailable)?;
            let completed = prompt.receive_signal("Completed").map_err(unavailable)?;
            prompt.call::<_, _, ()>("Prompt", &("",)).map_err(unavailable)?;
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let answer = completed.into_iter().next().map(|m| m.body().deserialize::<(bool, OwnedValue)>().map(|(dismissed, _)| dismissed).unwrap_or(true));
                let _ = tx.send(answer);
            });
            match rx.recv_timeout(std::time::Duration::from_secs(120)) {
                Ok(Some(false)) => Ok(()),
                Ok(_) => Err(StoreError::Refused("the keyring's question was dismissed".into())), // i18n: not shown (the log)
                Err(_) => Err(StoreError::Locked("the keyring's question was not answered".into())), // i18n: not shown (the log)
            }
        }

        /// Every item of ours, unlocked (asked when allowed): their paths.
        fn items(&self, conn: &Connection) -> Result<Vec<OwnedObjectPath>, StoreError> {
            let service = Proxy::new(conn, DEST, SERVICE_PATH, SERVICE).map_err(unavailable)?;
            let (mut unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = service.call("SearchItems", &(self.attrs(),)).map_err(unavailable)?;
            if !locked.is_empty() {
                self.unlock(conn, locked.clone())?;
                unlocked.extend(locked);
            }
            Ok(unlocked)
        }

        /// Whether a key can be kept here now: ours is there, or the default collection exists and is unlocked (or its unlock
        /// question can be shown). A keyring that answers but stays locked on a headless computer is not chosen.
        pub fn usable(&self) -> Result<(), StoreError> {
            if self.get()?.is_some() {
                return Ok(());
            }
            let (conn, _) = self.connect()?;
            let service = Proxy::new(&conn, DEST, SERVICE_PATH, SERVICE).map_err(unavailable)?;
            let (collection,): (OwnedObjectPath,) = service.call("ReadAlias", &("default",)).map_err(unavailable)?;
            if none_path(&collection) {
                return Err(StoreError::Unavailable("the Secret Service has no default collection".into())); // i18n: not shown (the log)
            }
            let c = Proxy::new(&conn, DEST, collection, COLLECTION).map_err(unavailable)?;
            let locked: bool = c.get_property("Locked").map_err(unavailable)?;
            if locked && !self.may_prompt {
                return Err(StoreError::Locked("the default collection is locked and no question can be asked here".into())); // i18n: not shown (the log)
            }
            Ok(())
        }

        /// The oldest of our items (two processes adding at once may make two; everyone takes the oldest).
        fn oldest(&self, conn: &Connection, items: Vec<OwnedObjectPath>) -> Result<Option<OwnedObjectPath>, StoreError> {
            let mut dated = Vec::new();
            for item in items {
                let p = Proxy::new(conn, DEST, item.clone(), ITEM).map_err(unavailable)?;
                let created: u64 = p.get_property("Created").unwrap_or(u64::MAX);
                dated.push((created, item.to_string(), item));
            }
            dated.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
            Ok(dated.into_iter().next().map(|d| d.2))
        }
    }

    impl KeyHolder for SecretServiceHolder {
        fn kind(&self) -> Kind {
            Kind::SecretService
        }

        fn get(&self) -> Result<Option<Zeroizing<[u8; 32]>>, StoreError> {
            let (conn, session) = self.connect()?;
            let items = self.items(&conn)?;
            let Some(item) = self.oldest(&conn, items)? else { return Ok(None) };
            let service = Proxy::new(&conn, DEST, SERVICE_PATH, SERVICE).map_err(unavailable)?;
            let (secrets,): (HashMap<OwnedObjectPath, Secret>,) = service.call("GetSecrets", &(vec![item.clone()], session)).map_err(unavailable)?;
            let secret = secrets.get(&item).ok_or_else(|| StoreError::Locked("the item gave no secret".into()))?; // i18n: not shown (the log)
            let value = Zeroizing::new(secret.2.clone());
            let key = <[u8; 32]>::try_from(value.as_slice()).map_err(|_| StoreError::Damaged("the Secret Service holds a key of another length".into()))?; // i18n: not shown (the log)
            Ok(Some(Zeroizing::new(key)))
        }

        fn add(&self, key: &[u8; 32]) -> Result<bool, StoreError> {
            let (conn, session) = self.connect()?;
            if !self.items(&conn)?.is_empty() {
                return Ok(false);
            }
            let service = Proxy::new(&conn, DEST, SERVICE_PATH, SERVICE).map_err(unavailable)?;
            let (collection,): (OwnedObjectPath,) = service.call("ReadAlias", &("default",)).map_err(unavailable)?;
            if none_path(&collection) {
                return Err(StoreError::Unavailable("the Secret Service has no default collection".into())); // i18n: not shown (the log)
            }
            self.unlock(&conn, vec![collection.clone()])?;
            let attrs: HashMap<String, String> = self.attributes.iter().cloned().collect();
            let mut props: HashMap<&str, Value> = HashMap::new();
            props.insert("org.freedesktop.Secret.Item.Label", Value::from(self.label.clone()));
            props.insert("org.freedesktop.Secret.Item.Attributes", Value::from(attrs));
            let secret: Secret = (session, Vec::new(), key.to_vec(), "application/octet-stream".to_string());
            let c = Proxy::new(&conn, DEST, collection, COLLECTION).map_err(unavailable)?;
            let (_, prompt): (OwnedObjectPath, OwnedObjectPath) = c.call("CreateItem", &(props, secret, false)).map_err(unavailable)?;
            if !none_path(&prompt) {
                if !self.may_prompt {
                    return Err(StoreError::Locked("the keyring asks before adding and no question can be asked here".into())); // i18n: not shown (the log)
                }
                self.prompt(&conn, prompt)?;
            }
            Ok(true)
        }

        fn delete(&self) -> Result<(), StoreError> {
            let (conn, _) = self.connect()?;
            for item in self.items(&conn)? {
                let p = Proxy::new(&conn, DEST, item, ITEM).map_err(unavailable)?;
                let _: OwnedObjectPath = p.call("Delete", &()).map_err(unavailable)?;
            }
            Ok(())
        }
    }
}

// ---- The store of My devices on this computer -----------------------------------------------------------------------------

/// The file beside the settings naming the store My devices chose on this computer (Linux): kept, so that a Secret Service
/// missing one day is never replaced by a new file key.
pub const STORE_FILE: &str = "devices-store";
/// The key file of My devices where it is a file (Linux without a Secret Service).
pub const KEY_FILE: &str = "devices-key";
/// The keychain item's service and account (Mac).
pub const KEYCHAIN_SERVICE: &str = "Orbiters - N4N0";
pub const KEYCHAIN_ACCOUNT: &str = "devices key"; // i18n: not shown (the name of a keychain item)

/// What decides which store a Linux computer uses: what [`STORE_FILE`] says, and whether a Secret Service answers now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Use this one (and remember it when `remember`).
    Use(Kind, bool),
    /// The one chosen earlier is not reachable now: wait, never another (what it sealed would be lost).
    Wait(Kind),
}

/// The Linux choice: what was chosen stays; with nothing chosen, the Secret Service when it answers, else the file.
pub fn choose(remembered: Option<Kind>, secret_service: Result<(), StoreError>) -> Choice {
    match (remembered, secret_service) {
        (Some(Kind::SecretService), Ok(())) => Choice::Use(Kind::SecretService, false),
        (Some(Kind::SecretService), Err(_)) => Choice::Wait(Kind::SecretService),
        (Some(kind), _) => Choice::Use(kind, false),
        (None, Ok(())) => Choice::Use(Kind::SecretService, true),
        // A keyring that is there and locked is not chosen blind: it may be unlocked later, but the file works now; the
        // choice is kept, so the file stays the store from then on.
        (None, Err(_)) => Choice::Use(Kind::File, true),
    }
}

/// A short tag of a settings folder (the Secret Service item's attribute): a test's folder never meets the app's.
#[cfg(any(test, target_os = "linux"))]
fn folder_tag(dir: &Path) -> String {
    use sha2::Digest as _;
    let h = sha2::Sha256::digest(dir.to_string_lossy().as_bytes());
    h[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// This system's store for My devices, its files in `dir` (the settings folder in the app; a test's or the test peer's own).
/// Windows: DPAPI. Mac: the login keychain, only for a build signed by its team (an ad-hoc build would be asked for the login
/// password at every update: My devices is absent there). Linux: the Secret Service, else a 0600 file (kept as chosen).
pub fn for_devices(dir: &Path) -> Result<Arc<dyn KeyStore>, StoreError> {
    #[cfg(windows)]
    {
        let _ = dir;
        Ok(Arc::new(Dpapi))
    }
    #[cfg(target_os = "macos")]
    {
        let _ = dir;
        if !crate::dpapi::team_signed() {
            return Err(StoreError::Unavailable("only a build signed by its team keeps My devices in the keychain".into())); // i18n: not shown (the log)
        }
        Ok(Arc::new(Keyed::new(KeychainHolder { service: KEYCHAIN_SERVICE.into(), account: KEYCHAIN_ACCOUNT.into(), file: None })))
    }
    #[cfg(target_os = "linux")]
    {
        let secret_service = || SecretServiceHolder {
            attributes: vec![("application".into(), "cc.orbiters.n4n0".into()), ("purpose".into(), "devices key".into()), ("folder".into(), folder_tag(dir))], // i18n: not shown (attributes)
            label: "Orbiters - N4N0: My devices".into(), // i18n: not shown (a keyring item's name)
            may_prompt: std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some(),
        };
        let marker = dir.join(STORE_FILE);
        let remembered = match std::fs::read_to_string(&marker) {
            Ok(text) => Some(Kind::from_name(&text).ok_or_else(|| StoreError::Damaged(format!("{} names no store", marker.display())))?), // i18n: not shown (the log)
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(StoreError::Locked(format!("{}: {e}", marker.display()))), // i18n: not shown (the log)
        };
        // Whether the Secret Service answers: its items can be searched (a locked one is asked only on a desktop).
        let answers = |h: &SecretServiceHolder| h.usable();
        let holder = secret_service();
        let probe = if remembered.is_none() || remembered == Some(Kind::SecretService) { answers(&holder) } else { Ok(()) };
        match choose(remembered, probe) {
            Choice::Wait(kind) => Err(StoreError::Locked(format!("the store chosen here ({}) does not answer now", kind.name()))), // i18n: not shown (the log)
            Choice::Use(kind, remember) => {
                if remember {
                    std::fs::create_dir_all(dir).map_err(|e| StoreError::Locked(format!("{e}")))?;
                    crate::write_atomic_private(&marker, kind.name().as_bytes()).map_err(|e| StoreError::Locked(format!("{e}")))?;
                }
                Ok(match kind {
                    Kind::SecretService => Arc::new(Keyed::new(holder)),
                    _ => Arc::new(Keyed::new(FileHolder { path: dir.join(KEY_FILE) })),
                })
            }
        }
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = dir;
        Err(StoreError::Unavailable("no store for My devices on this system".into())) // i18n: not shown (the log)
    }
}

/// The app's store for My devices (its settings folder), found once per run; a store that is locked now is asked again.
pub fn devices() -> Result<Arc<dyn KeyStore>, StoreError> {
    static FOUND: Mutex<Option<Arc<dyn KeyStore>>> = Mutex::new(None);
    let mut found = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(store) = found.as_ref() {
        return Ok(store.clone());
    }
    let store = for_devices(&crate::paths::config_dir())?;
    *found = Some(store.clone());
    Ok(store)
}

/// Whether My devices can be had here: the build can ([`crate::here::HERE`]) and a store for its keys exists (on a Mac, a
/// build signed by its team). A store locked now still counts: it is asked again when it is used.
pub fn devices_here() -> bool {
    if !crate::here::HERE.devices {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        crate::dpapi::team_signed()
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

// ---- Sealed files through a store -----------------------------------------------------------------------------------------

/// The first line of a file sealed through a store (not DPAPI's files, which are as [`crate::sealed`] writes them).
fn header(kind: Kind) -> Vec<u8> {
    format!("Orbiters keystore 1 {}\n", kind.name()).into_bytes() // i18n: not shown (a file's first bytes)
}

/// What the file `path` sealed through `store` holds: `Ok(None)` when there is none; `Err` when it is there and cannot be read
/// (locked, sealed by another store, damaged) — never "none".
pub fn read<T: serde::de::DeserializeOwned>(store: &dyn KeyStore, path: &Path, label: &[u8]) -> anyhow::Result<Option<T>> {
    if store.kind() == Kind::Dpapi {
        return crate::sealed::read(path, label);
    }
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let sealed = bytes.strip_prefix(header(store.kind()).as_slice()).ok_or_else(|| anyhow::anyhow!("{} was sealed by another store", path.display()))?; // i18n: not shown (the log)
    let plain = Zeroizing::new(store.open(sealed, label)?);
    Ok(Some(serde_json::from_slice(&plain)?))
}

/// Writes `value` sealed through `store`, whole or not at all. A file sealed by another store is never written over.
pub fn write<T: serde::Serialize>(store: &dyn KeyStore, path: &Path, value: &T, label: &[u8]) -> anyhow::Result<()> {
    if store.kind() == Kind::Dpapi {
        return crate::sealed::write(path, value, label);
    }
    if let Ok(old) = std::fs::read(path) {
        anyhow::ensure!(old.starts_with(&header(store.kind())), "{} was sealed by another store: left as it is", path.display()); // i18n: not shown (the log)
    }
    let plain = Zeroizing::new(serde_json::to_vec(value)?);
    let sealed = store.seal(&plain, label)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    Ok(crate::write_atomic_private(path, &[header(store.kind()).as_slice(), &sealed].concat())?)
}

/// Removes a file sealed through a store.
pub fn remove(store: &dyn KeyStore, path: &Path) -> std::io::Result<()> {
    if store.kind() == Kind::Dpapi {
        return crate::sealed::remove(path);
    }
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// One real round trip through `store`: seal, open, a wrong label refused, a tampered text refused. What the test peer's
/// `keystore` command and the machines' checks run.
pub fn round_trip(store: &dyn KeyStore) -> Result<(), String> {
    let secret = b"orbiters keystore round trip"; // i18n: not shown (a test's)
    let sealed = store.seal(secret, b"round-trip").map_err(|e| format!("seal: {e}"))?; // i18n: not shown (a test's)
    if sealed.windows(secret.len()).any(|w| w == secret) {
        return Err("the sealed text shows the secret".into()); // i18n: not shown (a test's)
    }
    let opened = store.open(&sealed, b"round-trip").map_err(|e| format!("open: {e}"))?; // i18n: not shown (a test's)
    if opened != secret {
        return Err("opened something else".into()); // i18n: not shown (a test's)
    }
    if store.open(&sealed, b"another use").is_ok() {
        return Err("another label opened it".into()); // i18n: not shown (a test's)
    }
    let mut tampered = sealed.clone();
    if let Some(last) = tampered.last_mut() {
        *last ^= 1;
    }
    if store.open(&tampered, b"round-trip").is_ok() {
        return Err("a tampered text opened".into()); // i18n: not shown (a test's)
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering::SeqCst;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orbiters-keystore-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_keyed_store_seals_for_one_label_and_one_key() {
        let store = Keyed::new(MemoryHolder::default());
        round_trip(&store).unwrap();
        let sealed = store.seal(b"hello", b"a").unwrap();
        // Another store (another key) does not open it.
        let other = Keyed::new(MemoryHolder::default());
        other.seal(b"x", b"a").unwrap();
        assert!(matches!(other.open(&sealed, b"a"), Err(StoreError::Damaged(_))));
        assert_eq!(store.open(&sealed, b"a").unwrap(), b"hello");
    }

    /// The key is added, never set over another one: a second process finds the first one's key and uses it.
    #[test]
    fn the_first_key_added_is_everyone_s() {
        let holder = MemoryHolder::default();
        holder.add(&[1; 32]).unwrap();
        let store = Keyed::new(holder);
        let sealed = store.seal(b"x", b"l").unwrap();
        let again = Keyed::new(MemoryHolder::default());
        again.holder().add(&[1; 32]).unwrap();
        assert_eq!(again.open(&sealed, b"l").unwrap(), b"x", "the same key: it opens");
        assert!(!store.holder().add(&[2; 32]).unwrap(), "never replaced");
    }

    /// Locked or gone is an error, never "none": nothing new is made over a key that cannot be read now, and it opens again
    /// once the store answers.
    #[test]
    fn a_locked_store_is_never_taken_for_an_empty_one() {
        let store = Keyed::new(MemoryHolder::default());
        let sealed = store.seal(b"kept", b"l").unwrap();
        // A fresh run (nothing kept in memory) with the store locked.
        let holder = MemoryHolder::default();
        holder.add(&store.key(false).unwrap()).unwrap();
        let fresh = Keyed::new(holder);
        fresh.holder().locked.store(true, SeqCst);
        assert!(matches!(fresh.open(&sealed, b"l"), Err(StoreError::Locked(_))));
        assert!(matches!(fresh.seal(b"new", b"l"), Err(StoreError::Locked(_))), "no new key while locked");
        fresh.holder().locked.store(false, SeqCst);
        assert_eq!(fresh.open(&sealed, b"l").unwrap(), b"kept");
        // An empty store never opens: there is nothing to open with (and no key is made to open with).
        let empty = Keyed::new(MemoryHolder::default());
        assert!(matches!(empty.open(&sealed, b"l"), Err(StoreError::Damaged(_))));
        assert!(empty.holder().get().unwrap().is_none(), "opening made no key");
    }

    #[test]
    fn a_file_key_is_one_only_the_person_reads_and_is_added_once() {
        let dir = temp("file");
        let holder = FileHolder { path: dir.join(KEY_FILE) };
        assert!(holder.get().unwrap().is_none());
        assert!(holder.add(&[3; 32]).unwrap());
        assert!(!holder.add(&[4; 32]).unwrap(), "another process's key is not replaced");
        assert_eq!(*holder.get().unwrap().unwrap(), [3; 32]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(dir.join(KEY_FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::write(dir.join(KEY_FILE), b"short").unwrap();
        assert!(matches!(holder.get(), Err(StoreError::Damaged(_))), "damage is not none");
        holder.delete().unwrap();
        // Two racers at once end with one key.
        let keys: Vec<[u8; 32]> = std::thread::scope(|s| {
            let racers: Vec<_> = (0..8)
                .map(|_| {
                    let path = dir.join(KEY_FILE);
                    s.spawn(move || *Keyed::new(FileHolder { path }).key(true).unwrap())
                })
                .collect();
            racers.into_iter().map(|r| r.join().unwrap()).collect()
        });
        assert!(keys.iter().all(|k| *k == keys[0]), "one key for all");
        assert!(std::fs::read_dir(&dir).unwrap().flatten().all(|e| e.file_name() == KEY_FILE), "nothing left beside it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_sealed_file_names_its_store_and_another_store_never_opens_nor_replaces_it() {
        let dir = temp("files");
        let path = dir.join("devices-v2-test.bin");
        let a = Keyed::new(MemoryHolder::default());
        assert!(read::<serde_json::Value>(&a, &path, b"l").unwrap().is_none());
        write(&a, &path, &serde_json::json!({ "key": "secret-value" }), b"l").unwrap();
        let on_disk = std::fs::read(&path).unwrap();
        assert!(on_disk.starts_with(b"Orbiters keystore 1 memory\n"));
        assert!(!on_disk.windows(12).any(|w| w == b"secret-value"));
        assert_eq!(read::<serde_json::Value>(&a, &path, b"l").unwrap().unwrap()["key"], "secret-value");
        assert!(read::<serde_json::Value>(&a, &path, b"other").is_err(), "another label");
        let file_store = Keyed::new(FileHolder { path: dir.join(KEY_FILE) });
        assert!(read::<serde_json::Value>(&file_store, &path, b"l").is_err(), "sealed by another store: an error, not none");
        assert!(write(&file_store, &path, &serde_json::json!({}), b"l").is_err(), "and never written over");
        assert_eq!(std::fs::read(&path).unwrap(), on_disk);
        remove(&a, &path).unwrap();
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Linux: the Secret Service when it answers, else the file; the choice stays (a missing keyring one day never makes a new
    /// file key that would lose the devices).
    #[test]
    fn the_linux_choice_stays_with_what_was_chosen() {
        let no = || Err(StoreError::Unavailable("no bus".into()));
        assert_eq!(choose(None, Ok(())), Choice::Use(Kind::SecretService, true));
        assert_eq!(choose(None, no()), Choice::Use(Kind::File, true));
        assert_eq!(choose(None, Err(StoreError::Locked("x".into()))), Choice::Use(Kind::File, true));
        assert_eq!(choose(Some(Kind::SecretService), Ok(())), Choice::Use(Kind::SecretService, false));
        assert_eq!(choose(Some(Kind::SecretService), no()), Choice::Wait(Kind::SecretService), "never the file instead");
        assert_eq!(choose(Some(Kind::File), Ok(())), Choice::Use(Kind::File, false), "a Secret Service appearing later changes nothing");
        assert_eq!(Kind::from_name("secret-service\n"), Some(Kind::SecretService));
        assert_ne!(folder_tag(Path::new("/a")), folder_tag(Path::new("/b")));
    }

    /// This computer's own store for My devices, in a throwaway folder: a real round trip (Windows: DPAPI; Linux: the
    /// Secret Service or the file; a Mac: only a team-signed build has one).
    #[test]
    fn this_computer_s_store_for_my_devices_round_trips() {
        let dir = temp("here");
        match for_devices(&dir) {
            Ok(store) => round_trip(&*store).unwrap(),
            // A Mac build that is not team-signed has none (My devices is absent there); everywhere else there is one.
            Err(e) if cfg!(target_os = "macos") => eprintln!("no store here: {e}"),
            Err(e) => panic!("{e}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
