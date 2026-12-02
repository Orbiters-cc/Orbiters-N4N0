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
    /// The lock file every process of this folder takes to make the first key (review K05): the holder is searched again under
    /// it, so two first starts cannot each add a key of their own.
    lock: Option<PathBuf>,
}

impl<H: KeyHolder> Keyed<H> {
    pub fn new(holder: H) -> Self {
        Self { holder, key: Mutex::new(None), lock: None }
    }

    /// Makes the first key under `lock` (a file beside the folder's other files), across processes.
    pub fn locked_by(mut self, lock: PathBuf) -> Self {
        self.lock = Some(lock);
        self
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
                let _held = match &self.lock {
                    Some(path) => Some(files::lock(path).map_err(|e| StoreError::Locked(format!("{}: {e}", path.display())))?), // i18n: not shown (the log)
                    None => None,
                };
                // Searched again under the lock: another process may have made it meanwhile.
                match self.holder.get()? {
                    Some(key) => key,
                    None => {
                        let mut fresh = Zeroizing::new([0u8; 32]);
                        random(&mut fresh[..])?;
                        // Added, or another (unlocked) process made it first: whichever is there now is the key.
                        self.holder.add(&fresh)?;
                        self.holder.get()?.ok_or_else(|| StoreError::Locked("the key was added and is not there yet".into()))? // i18n: not shown (the log)
                    }
                }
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

/// Files of secrets, one way each (review K01, K03, K06, K10): made new only where nothing is, replaced whole, read only as
/// regular files, a key file checked on the opened file, every temporary file this call's own, the folder synced after.
pub mod files {
    use std::fs::{File, OpenOptions};
    use std::io::{self, Read as _, Write as _};
    use std::path::{Path, PathBuf};
    use zeroize::Zeroizing;

    fn private(o: &mut OpenOptions) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            o.mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
        }
        let _ = o;
    }

    /// An exclusive lock on `path` (made private if missing, never truncated, never through a link), held while the file is.
    pub fn lock(path: &Path) -> io::Result<File> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut o = OpenOptions::new();
        o.create(true).truncate(false).write(true);
        private(&mut o);
        let f = o.open(path)?;
        f.lock()?;
        Ok(f)
    }

    /// A temporary file of this call's own beside `path`: created new and private under a random name (another one on a
    /// collision), so it is never someone else's file and never reached through a link planted there.
    fn own_temp(path: &Path) -> io::Result<(PathBuf, File)> {
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        for _ in 0..32 {
            let mut r = [0u8; 8];
            super::random(&mut r).map_err(|e| io::Error::other(e.to_string()))?;
            let tmp = path.with_file_name(format!(".{name}.{:016x}.tmp", u64::from_le_bytes(r)));
            let mut o = OpenOptions::new();
            o.write(true).create_new(true);
            private(&mut o);
            match o.open(&tmp) {
                Ok(f) => return Ok((tmp, f)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::new(io::ErrorKind::AlreadyExists, "no free temporary name")) // i18n: not shown (the log)
    }

    fn fill(tmp: &Path, mut f: File, bytes: &[u8]) -> io::Result<()> {
        let written = f.write_all(bytes).and_then(|()| f.sync_all());
        drop(f);
        if written.is_err() {
            let _ = std::fs::remove_file(tmp);
        }
        written
    }

    /// The folder of `path` synced, so that a name just published survives a power cut (Unix; Windows' rename is durable).
    fn sync_dir(path: &Path) -> io::Result<()> {
        #[cfg(unix)]
        if let Some(dir) = path.parent() {
            File::open(dir)?.sync_all()?;
        }
        let _ = path;
        Ok(())
    }

    /// Publishes `bytes` at `path` only where nothing is (a hard link of a whole private file): `AlreadyExists` when anything is
    /// there, which is never replaced. A filesystem without hard links refuses (no weaker fallback).
    pub fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
        let (tmp, f) = own_temp(path)?;
        fill(&tmp, f, bytes)?;
        let published = std::fs::hard_link(&tmp, path);
        let _ = std::fs::remove_file(&tmp);
        published?;
        sync_dir(path)
    }

    /// Replaces `path` with `bytes` whole: a crash leaves the old file or the new one.
    pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
        let (tmp, f) = own_temp(path)?;
        fill(&tmp, f, bytes)?;
        if let Err(e) = std::fs::rename(&tmp, path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        sync_dir(path)
    }

    /// The bytes of the regular file `path`: `None` only when there is nothing at that name; a link (even a dangling one), a
    /// folder or a special file is an error, never "none".
    pub fn read_regular(path: &Path) -> io::Result<Option<Vec<u8>>> {
        match std::fs::symlink_metadata(path) {
            Ok(m) if m.file_type().is_file() => {}
            Ok(_) => return Err(io::Error::new(io::ErrorKind::InvalidData, "not a regular file")), // i18n: not shown (the log)
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        }
        let mut o = OpenOptions::new();
        o.read(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::custom_flags(&mut o, libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC);
        let mut f = o.open(path)?;
        if !f.metadata()?.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "not a regular file")); // i18n: not shown (the log)
        }
        let mut bytes = Vec::new();
        f.read_to_end(&mut bytes)?;
        Ok(Some(bytes))
    }

    /// Reads at most 33 bytes: a key is exactly 32.
    fn key_from(mut f: File) -> io::Result<Option<Zeroizing<[u8; 32]>>> {
        let mut buf = Zeroizing::new([0u8; 33]);
        let mut n = 0;
        while n < buf.len() {
            match f.read(&mut buf[n..])? {
                0 => break,
                k => n += k,
            }
        }
        if n != 32 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "not a key (another length)")); // i18n: not shown (the log)
        }
        let mut key = Zeroizing::new([0u8; 32]);
        key.copy_from_slice(&buf[..32]);
        Ok(Some(key))
    }

    /// A key file only this user can read, judged on the OPENED file and its opened folder (review K03): the folder this user's
    /// (or root's) and writable by no one else; the file reached without following a link, regular, this user's, readable by no
    /// one else (`PermissionDenied`: an exposed key is never used, whoever may have copied it). `None` when there is none.
    #[cfg(unix)]
    pub fn read_private_key(path: &Path) -> io::Result<Option<Zeroizing<[u8; 32]>>> {
        use std::os::unix::ffi::OsStrExt as _;
        use std::os::unix::fs::MetadataExt as _;
        use std::os::unix::io::{AsRawFd as _, FromRawFd as _};
        let denied = |why: &str| io::Error::new(io::ErrorKind::PermissionDenied, why.to_string());
        // SAFETY: geteuid has no preconditions.
        let me = unsafe { libc::geteuid() };
        let d = match open_private_dir(path) {
            Ok(d) => d,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let name = std::ffi::CString::new(path.file_name().unwrap_or_default().as_bytes()).map_err(|_| denied("not a file name"))?; // i18n: not shown (the log)
        // SAFETY: a valid folder descriptor and a NUL-terminated name; the descriptor returned is owned by the File below.
        let fd = unsafe { libc::openat(d.as_raw_fd(), name.as_ptr(), libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC) };
        if fd < 0 {
            let e = io::Error::last_os_error();
            return match e.raw_os_error() {
                Some(libc::ENOENT) => Ok(None),
                Some(libc::ELOOP) => Err(denied("a link where the key file should be")), // i18n: not shown (the log)
                _ => Err(e),
            };
        }
        // SAFETY: `fd` was just opened and is owned by nothing else.
        let f = unsafe { File::from_raw_fd(fd) };
        let m = f.metadata()?;
        if !m.file_type().is_file() {
            return Err(denied("not a regular file where the key file should be")); // i18n: not shown (the log)
        }
        if m.uid() != me || m.mode() & 0o077 != 0 {
            return Err(denied("the key file can be read by other users: it is not used")); // i18n: not shown (the log)
        }
        key_from(f)
    }

    /// The opened folder of `path`, this user's (or root's) and writable by no one else.
    #[cfg(unix)]
    fn open_private_dir(path: &Path) -> io::Result<File> {
        use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
        // SAFETY: geteuid has no preconditions.
        let me = unsafe { libc::geteuid() };
        let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let d = OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | libc::O_CLOEXEC).open(dir)?;
        let dm = d.metadata()?;
        if (dm.uid() != me && dm.uid() != 0) || dm.mode() & 0o022 != 0 {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the key's folder can be changed by other users")); // i18n: not shown (the log)
        }
        Ok(d)
    }

    /// Whether the folder of `path` is one only this user can change (the folder of a key file; missing: fine, made later).
    #[cfg(unix)]
    pub fn private_dir(path: &Path) -> io::Result<()> {
        match open_private_dir(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Elsewhere (Windows: tests only) the folder's own rights.
    #[cfg(not(unix))]
    pub fn read_private_key(path: &Path) -> io::Result<Option<Zeroizing<[u8; 32]>>> {
        if read_regular(path)?.is_none() {
            return Ok(None);
        }
        key_from(File::open(path)?)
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

    /// Read through the opened file, never the path (review K03): a link, a special file, a file of another owner or one other
    /// users may read is refused, never used; at most 33 bytes are read.
    fn get(&self) -> Result<Option<Zeroizing<[u8; 32]>>, StoreError> {
        match files::read_private_key(&self.path) {
            Ok(key) => Ok(key),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Err(StoreError::Refused(format!("{}: {e}", self.path.display()))), // i18n: not shown (the log)
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => Err(StoreError::Damaged(format!("{}: {e}", self.path.display()))), // i18n: not shown (the log)
            Err(e) => Err(StoreError::Locked(format!("{}: {e}", self.path.display()))), // i18n: not shown (the log)
        }
    }

    fn add(&self, key: &[u8; 32]) -> Result<bool, StoreError> {
        let io = |e: std::io::Error| StoreError::Locked(format!("{}: {e}", self.path.display())); // i18n: not shown (the log)
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        match files::write_new(&self.path, key) {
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
                // The login keychain itself, not "the default keychain" (which the person may switch to another one, review note).
                None => {
                    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).ok_or_else(|| StoreError::Unavailable("no home folder".into()))?; // i18n: not shown (the log)
                    let dir = home.join("Library/Keychains");
                    let path = [dir.join("login.keychain-db"), dir.join("login.keychain")].into_iter().find(|p| p.is_file()).ok_or_else(|| StoreError::Unavailable("no login keychain".into()))?; // i18n: not shown (the log)
                    SecKeychain::open(&path).map_err(|e| StoreError::Unavailable(format!("{}: {e}", path.display()))) // i18n: not shown (the log)
                }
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

    }

    impl KeyHolder for SecretServiceHolder {
        fn kind(&self) -> Kind {
            Kind::SecretService
        }

        /// The key of our item. Several items (two processes that added at once without the folder's lock) are used only when
        /// they hold the same key; different keys are refused, never chosen between (review K05).
        fn get(&self) -> Result<Option<Zeroizing<[u8; 32]>>, StoreError> {
            let (conn, session) = self.connect()?;
            let items = self.items(&conn)?;
            if items.is_empty() {
                return Ok(None);
            }
            let service = Proxy::new(&conn, DEST, SERVICE_PATH, SERVICE).map_err(unavailable)?;
            let (secrets,): (HashMap<OwnedObjectPath, Secret>,) = service.call("GetSecrets", &(items.clone(), session)).map_err(unavailable)?;
            let mut found: Option<Zeroizing<[u8; 32]>> = None;
            for item in &items {
                let secret = secrets.get(item).ok_or_else(|| StoreError::Locked("an item gave no secret".into()))?; // i18n: not shown (the log)
                let value = Zeroizing::new(secret.2.clone());
                let key = Zeroizing::new(<[u8; 32]>::try_from(value.as_slice()).map_err(|_| StoreError::Damaged("the Secret Service holds a key of another length".into()))?); // i18n: not shown (the log)
                match &found {
                    Some(k) if **k != *key => return Err(StoreError::Damaged("the Secret Service holds two different keys for this folder: remove the newer one in the keyring app".into())), // i18n: not shown (the log)
                    Some(_) => {}
                    None => found = Some(key),
                }
            }
            Ok(found)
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

/// What decides which store a Linux computer uses: what [`STORE_FILE`] says, what the devices' files there were sealed by, and
/// whether a Secret Service answers now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Use this one (and remember it when `remember`).
    Use(Kind, bool),
    /// The one chosen earlier is not reachable now: wait, never another (what it sealed would be lost).
    Wait(Kind),
    /// Nothing is chosen: what is there disagrees, names a store Linux does not have, or the person declined the keyring.
    Refuse(String),
}

/// The Linux choice (review K04): what was chosen stays, and must agree with the store the devices' files there name; with
/// nothing remembered, those files decide; on a fresh install, the Secret Service when it can keep a key now, the file when
/// there is none or it cannot ask anyone (headless) — never the file because the person said no to the keyring.
pub fn choose(remembered: Option<Kind>, files: &[Kind], secret_service: Result<(), StoreError>) -> Choice {
    let linux = |k: Kind| matches!(k, Kind::SecretService | Kind::File);
    if let Some(bad) = remembered.into_iter().chain(files.iter().copied()).find(|k| !linux(*k)) {
        return Choice::Refuse(format!("{} is not a store of this system", bad.name())); // i18n: not shown (the log)
    }
    let evidence = files.first().copied();
    if files.iter().any(|k| Some(*k) != evidence) || remembered.zip(evidence).is_some_and(|(r, e)| r != e) {
        return Choice::Refuse("the devices' files here were sealed by different stores".into()); // i18n: not shown (the log)
    }
    let known = remembered.or(evidence);
    let remember = remembered.is_none();
    match (known, secret_service) {
        (Some(Kind::SecretService), Ok(())) => Choice::Use(Kind::SecretService, remember),
        (Some(Kind::SecretService), Err(_)) => Choice::Wait(Kind::SecretService),
        (Some(kind), _) => Choice::Use(kind, remember),
        (None, Ok(())) => Choice::Use(Kind::SecretService, true),
        (None, Err(StoreError::Refused(why))) => Choice::Refuse(format!("the keyring was declined: {why}")), // i18n: not shown (the log)
        // No keyring here, or one that cannot ask anybody (a headless computer): the file, remembered from then on.
        (None, Err(_)) => Choice::Use(Kind::File, true),
    }
}

/// The stores the devices' files in `dir` name on their first line.
#[cfg(any(test, target_os = "linux"))]
fn kinds_of_files(dir: &Path) -> Vec<Kind> {
    use std::io::Read as _;
    let mut kinds: Vec<Kind> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with("devices-v2-") && n.ends_with(".bin")))
        .filter_map(|e| {
            let mut head = [0u8; 64];
            let n = std::fs::File::open(e.path()).and_then(|mut f| f.read(&mut head)).ok()?;
            // Only the first line is text: the sealed bytes after it are not (a Pi run found the whole read refused as UTF-8).
            let line = head[..n].split(|b| *b == b'\n').next()?;
            let line = std::str::from_utf8(line).ok()?.to_string();
            Kind::from_name(line.strip_prefix("Orbiters keystore 1 ")?)
        })
        .collect();
    kinds.dedup();
    kinds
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
        // One selection at a time across processes (review K04): the marker is read again under the lock and published once.
        std::fs::create_dir_all(dir).map_err(|e| StoreError::Locked(format!("{e}")))?;
        let lock = dir.join(".devices-store.lock");
        let _held = files::lock(&lock).map_err(|e| StoreError::Locked(format!("{}: {e}", lock.display())))?; // i18n: not shown (the log)
        let marker = dir.join(STORE_FILE);
        let remembered = match files::read_regular(&marker) {
            Ok(Some(text)) => Some(std::str::from_utf8(&text).ok().and_then(Kind::from_name).ok_or_else(|| StoreError::Damaged(format!("{} names no store", marker.display())))?), // i18n: not shown (the log)
            Ok(None) => None,
            Err(e) => return Err(StoreError::Locked(format!("{}: {e}", marker.display()))), // i18n: not shown (the log)
        };
        let holder = secret_service();
        let evidence = kinds_of_files(dir);
        let known = remembered.or(evidence.first().copied());
        // Whether the Secret Service can keep a key now (a locked one is asked only on a desktop).
        let probe = if known.is_none() || known == Some(Kind::SecretService) { holder.usable() } else { Ok(()) };
        match choose(remembered, &evidence, probe) {
            Choice::Wait(kind) => Err(StoreError::Locked(format!("the store chosen here ({}) does not answer now", kind.name()))), // i18n: not shown (the log)
            Choice::Refuse(why) => Err(StoreError::Refused(why)),
            Choice::Use(kind, remember) => {
                if remember {
                    files::write_new(&marker, kind.name().as_bytes()).map_err(|e| StoreError::Locked(format!("{}: {e}", marker.display())))?; // i18n: not shown (the log)
                }
                let key_lock = dir.join(".devices-key.lock");
                Ok(match kind {
                    Kind::SecretService => Arc::new(Keyed::new(holder).locked_by(key_lock)),
                    _ => Arc::new(Keyed::new(FileHolder { path: dir.join(KEY_FILE) }).locked_by(key_lock)),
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

/// The first line of a file sealed through a keyed store (DPAPI's files have none: byte for byte as [`crate::sealed`] wrote them).
fn header(kind: Kind) -> Vec<u8> {
    format!("Orbiters keystore 1 {}\n", kind.name()).into_bytes() // i18n: not shown (a file's first bytes)
}

/// Which version of a sealed file a writer authenticated (read and opened, or wrote itself): the SHA-256 of its bytes on disk.
/// A writer replaces a file only while it is still that version (review K01): a file restored or replaced meanwhile, one of
/// another store, key or account, a link or anything unreadable is never written over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen([u8; 32]);

fn seen_of(bytes: &[u8]) -> Seen {
    use sha2::Digest as _;
    Seen(sha2::Sha256::digest(bytes).into())
}

fn encode(store: &dyn KeyStore, plain: &[u8], label: &[u8]) -> Result<Vec<u8>, StoreError> {
    let sealed = store.seal(plain, label)?;
    Ok(match store.kind() {
        Kind::Dpapi => sealed,
        kind => [header(kind).as_slice(), &sealed].concat(),
    })
}

fn decode(store: &dyn KeyStore, path: &Path, bytes: &[u8], label: &[u8]) -> anyhow::Result<Zeroizing<Vec<u8>>> {
    let sealed = match store.kind() {
        Kind::Dpapi => bytes,
        kind => bytes.strip_prefix(header(kind).as_slice()).ok_or_else(|| anyhow::anyhow!("{} was sealed by another store", path.display()))?, // i18n: not shown (the log)
    };
    Ok(Zeroizing::new(store.open(sealed, label)?))
}

/// The lock every writer of `path` takes (across processes).
fn lock_of(path: &Path) -> PathBuf {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    path.with_file_name(format!(".{name}.lock"))
}

/// What the file `path` sealed through `store` holds, and the version read: `Ok(None)` only when there is no file at all; `Err`
/// when anything is there that cannot be authenticated (locked, another store or key, a link, damaged) — never "none".
pub fn read<T: serde::de::DeserializeOwned>(store: &dyn KeyStore, path: &Path, label: &[u8]) -> anyhow::Result<Option<(T, Seen)>> {
    let Some(bytes) = files::read_regular(path)? else { return Ok(None) };
    let plain = decode(store, path, &bytes, label)?;
    Ok(Some((serde_json::from_slice(&plain)?, seen_of(&bytes))))
}

/// Writes `value` sealed through `store`, whole or not at all, and returns the version written. `seen` is the version this
/// writer authenticated: `None` creates the file and fails if anything is there; `Some` replaces it only while it is still that
/// version. Under a lock every writer of the file takes, so the check and the replacement are one step for them.
pub fn write<T: serde::Serialize>(store: &dyn KeyStore, path: &Path, value: &T, label: &[u8], seen: Option<Seen>) -> anyhow::Result<Seen> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let plain = Zeroizing::new(serde_json::to_vec(value)?);
    let bytes = encode(store, &plain, label)?;
    let _held = files::lock(&lock_of(path))?;
    let now = files::read_regular(path)?.map(|b| seen_of(&b));
    match (seen, now) {
        (None, None) => files::write_new(path, &bytes)?,
        (Some(s), Some(n)) if s == n => files::replace(path, &bytes)?,
        (None, Some(_)) => anyhow::bail!("{} exists and was not read by this writer: left as it is", path.display()), // i18n: not shown (the log)
        (Some(_), None) => anyhow::bail!("{} went away since it was read: not made again", path.display()), // i18n: not shown (the log)
        (Some(_), Some(_)) => anyhow::bail!("{} changed since it was read (restored or replaced): left as it is", path.display()), // i18n: not shown (the log)
    }
    Ok(seen_of(&bytes))
}

/// Removes `path` only while it is still the version `seen` (review K09): a file swapped in meanwhile is left as it is.
pub fn remove(path: &Path, seen: Seen) -> anyhow::Result<()> {
    let _held = files::lock(&lock_of(path))?;
    match files::read_regular(path)? {
        None => Ok(()),
        Some(b) if seen_of(&b) == seen => Ok(std::fs::remove_file(path)?),
        Some(_) => anyhow::bail!("{} changed since it was read: not removed", path.display()), // i18n: not shown (the log)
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

    /// A private file in tests (Unix: 0600, as the app makes them).
    fn private_write(path: &Path, bytes: &[u8]) {
        let _ = std::fs::remove_file(path);
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        std::io::Write::write_all(&mut o.open(path).unwrap(), bytes).unwrap();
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
        private_write(&dir.join(KEY_FILE), b"short");
        assert!(matches!(holder.get(), Err(StoreError::Damaged(_))), "damage is not none");
        private_write(&dir.join(KEY_FILE), &[5; 40]);
        assert!(matches!(holder.get(), Err(StoreError::Damaged(_))), "longer than a key: not a key");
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

    /// Review K03: a key file other users can read, a link to a key, a key file in a folder others can write, or a FIFO where
    /// the key should be is refused on the opened file, never used (and never blocks the start).
    #[cfg(unix)]
    #[test]
    fn an_exposed_linked_or_special_key_file_is_refused() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = temp("exposed");
        let path = dir.join(KEY_FILE);
        let holder = FileHolder { path: path.clone() };
        private_write(&path, &[7; 32]);
        assert_eq!(*holder.get().unwrap().unwrap(), [7; 32]);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        assert!(matches!(holder.get(), Err(StoreError::Refused(_))), "group-readable: refused");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o604)).unwrap();
        assert!(matches!(holder.get(), Err(StoreError::Refused(_))), "world-readable: refused");
        std::fs::remove_file(&path).unwrap();
        let elsewhere = dir.join("shared-key");
        private_write(&elsewhere, &[8; 32]);
        std::os::unix::fs::symlink(&elsewhere, &path).unwrap();
        assert!(matches!(holder.get(), Err(StoreError::Refused(_))), "a link: refused");
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(dir.join("nothing"), &path).unwrap();
        assert!(holder.get().is_err(), "a dangling link is not \"no key\"");
        std::fs::remove_file(&path).unwrap();
        let fifo = std::ffi::CString::new(path.to_string_lossy().as_bytes()).unwrap();
        // SAFETY: a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        assert!(matches!(holder.get(), Err(StoreError::Refused(_))), "a FIFO: refused at once, not waited on");
        std::fs::remove_file(&path).unwrap();
        private_write(&path, &[7; 32]);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(matches!(holder.get(), Err(StoreError::Refused(_))), "a folder others can write: refused");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(*holder.get().unwrap().unwrap(), [7; 32]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_sealed_file_names_its_store_and_another_store_never_opens_nor_replaces_it() {
        let dir = temp("files");
        let path = dir.join("devices-v2-test.bin");
        let a = Keyed::new(MemoryHolder::default());
        assert!(read::<serde_json::Value>(&a, &path, b"l").unwrap().is_none());
        let seen = write(&a, &path, &serde_json::json!({ "key": "secret-value" }), b"l", None).unwrap();
        let on_disk = std::fs::read(&path).unwrap();
        assert!(on_disk.starts_with(b"Orbiters keystore 1 memory\n"));
        assert!(!on_disk.windows(12).any(|w| w == b"secret-value"));
        let (value, seen_read) = read::<serde_json::Value>(&a, &path, b"l").unwrap().unwrap();
        assert_eq!((value["key"].as_str(), seen_read), (Some("secret-value"), seen));
        assert!(read::<serde_json::Value>(&a, &path, b"other").is_err(), "another label");
        let file_store = Keyed::new(FileHolder { path: dir.join(KEY_FILE) });
        assert!(read::<serde_json::Value>(&file_store, &path, b"l").is_err(), "sealed by another store: an error, not none");
        assert!(write(&file_store, &path, &serde_json::json!({}), b"l", None).is_err(), "and never written over");
        assert!(write(&file_store, &path, &serde_json::json!({}), b"l", Some(seen)).is_ok(), "only by the version's own writer");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review K01: a writer replaces its file only while it is the version it authenticated. A file restored or swapped in
    /// meanwhile (another installation's, another key's, the same store's older copy), removed, or present when it creates one is
    /// left exactly as it is; two first writers at once: one wins. Removal is scoped the same way (K09).
    #[test]
    fn a_file_restored_or_replaced_meanwhile_is_never_written_over() {
        let dir = temp("restored");
        let path = dir.join("devices-v2-test.bin");
        let store = Keyed::new(MemoryHolder::default());
        let first = write(&store, &path, &serde_json::json!({ "n": 1 }), b"l", None).unwrap();
        let backup = std::fs::read(&path).unwrap();
        let second = write(&store, &path, &serde_json::json!({ "n": 2 }), b"l", Some(first)).unwrap();
        // A backup restored under the running writer: same store, same key, an older version.
        std::fs::write(&path, &backup).unwrap();
        assert!(write(&store, &path, &serde_json::json!({ "n": 3 }), b"l", Some(second)).is_err(), "restored meanwhile");
        assert_eq!(std::fs::read(&path).unwrap(), backup, "left exactly as restored");
        assert!(remove(&path, second).is_err(), "nor removed");
        assert_eq!(std::fs::read(&path).unwrap(), backup);
        // Another installation's file (another key) put there.
        let other = Keyed::new(MemoryHolder::default());
        std::fs::remove_file(&path).unwrap();
        let theirs = write(&other, &path, &serde_json::json!({ "n": 9 }), b"l", None).unwrap();
        let their_bytes = std::fs::read(&path).unwrap();
        assert!(write(&store, &path, &serde_json::json!({ "n": 4 }), b"l", Some(first)).is_err());
        assert!(write(&store, &path, &serde_json::json!({ "n": 4 }), b"l", None).is_err(), "creating never replaces");
        assert_eq!(std::fs::read(&path).unwrap(), their_bytes);
        // Removed since it was read: not made again blind.
        remove(&path, theirs).unwrap();
        assert!(write(&store, &path, &serde_json::json!({ "n": 5 }), b"l", Some(second)).is_err());
        assert!(!path.exists());
        // Two first writers at once: exactly one creates it.
        let made: Vec<bool> = std::thread::scope(|s| {
            let racers: Vec<_> = (0..8).map(|i| {
                let (path, store) = (path.clone(), &store);
                s.spawn(move || write(store, &path, &serde_json::json!({ "n": i }), b"l", None).is_ok())
            }).collect();
            racers.into_iter().map(|r| r.join().unwrap()).collect()
        });
        assert_eq!(made.iter().filter(|m| **m).count(), 1, "one first writer");
        assert!(std::fs::read_dir(&dir).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".tmp")), "no temporary file left");
        #[cfg(unix)]
        {
            std::fs::remove_file(&path).unwrap();
            std::os::unix::fs::symlink(dir.join("gone"), &path).unwrap();
            assert!(read::<serde_json::Value>(&store, &path, b"l").is_err(), "a dangling link is not \"no file\"");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review K05: a holder that can keep two items for one folder (the Secret Service's CreateItem without replacement): first
    /// starts at once agree on one key under the folder's lock; holders that disagree are refused, never chosen between.
    #[test]
    fn first_starts_at_once_make_one_key_under_the_folder_s_lock() {
        #[derive(Clone, Default)]
        struct Many(Arc<Mutex<Vec<[u8; 32]>>>);
        impl KeyHolder for Many {
            fn kind(&self) -> Kind {
                Kind::Memory
            }
            fn get(&self) -> Result<Option<Zeroizing<[u8; 32]>>, StoreError> {
                let items = self.0.lock().unwrap();
                match items.first() {
                    Some(k) if items.iter().any(|x| x != k) => Err(StoreError::Damaged("two keys".into())),
                    k => Ok(k.map(|k| Zeroizing::new(*k))),
                }
            }
            fn add(&self, key: &[u8; 32]) -> Result<bool, StoreError> {
                std::thread::sleep(std::time::Duration::from_millis(20)); // the search and the creation are apart
                self.0.lock().unwrap().push(*key);
                Ok(true)
            }
            fn delete(&self) -> Result<(), StoreError> {
                self.0.lock().unwrap().clear();
                Ok(())
            }
        }
        let dir = temp("one-key");
        let many = Many::default();
        let keys: Vec<Result<Zeroizing<[u8; 32]>, StoreError>> = std::thread::scope(|s| {
            let racers: Vec<_> = (0..6).map(|_| {
                let (many, lock) = (many.clone(), dir.join(".devices-key.lock"));
                s.spawn(move || Keyed::new(many).locked_by(lock).key(true))
            }).collect();
            racers.into_iter().map(|r| r.join().unwrap()).collect()
        });
        assert!(keys.iter().all(|k| k.is_ok()), "{:?}", keys.iter().filter(|k| k.is_err()).count());
        assert_eq!(many.0.lock().unwrap().len(), 1, "one item made");
        many.0.lock().unwrap().push([9; 32]);
        assert!(matches!(Keyed::new(many.clone()).key(false), Err(StoreError::Damaged(_))), "two different keys: refused");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Linux: the Secret Service when it can keep a key, else the file; the choice stays and must agree with the devices'
    /// files there; nothing else (review K04).
    #[test]
    fn the_linux_choice_stays_with_what_was_chosen() {
        let no = || Err(StoreError::Unavailable("no bus".into()));
        let (ss, file) = (Kind::SecretService, Kind::File);
        assert_eq!(choose(None, &[], Ok(())), Choice::Use(ss, true));
        assert_eq!(choose(None, &[], no()), Choice::Use(file, true));
        assert_eq!(choose(None, &[], Err(StoreError::Locked("x".into()))), Choice::Use(file, true), "headless: the file");
        assert!(matches!(choose(None, &[], Err(StoreError::Refused("no".into()))), Choice::Refuse(_)), "declined: never the file");
        assert_eq!(choose(Some(ss), &[], Ok(())), Choice::Use(ss, false));
        assert_eq!(choose(Some(ss), &[], no()), Choice::Wait(ss), "never the file instead");
        assert_eq!(choose(Some(file), &[], Ok(())), Choice::Use(file, false), "a Secret Service appearing later changes nothing");
        // The marker lost (a restore without it) during a keyring outage: the files say which, and it waits.
        assert_eq!(choose(None, &[ss], no()), Choice::Wait(ss));
        assert_eq!(choose(None, &[file], Ok(())), Choice::Use(file, true));
        assert!(matches!(choose(None, &[ss, file], Ok(())), Choice::Refuse(_)), "files of two stores");
        assert!(matches!(choose(Some(file), &[ss], Ok(())), Choice::Refuse(_)), "a marker the files contradict");
        assert!(matches!(choose(Some(Kind::Keychain), &[], Ok(())), Choice::Refuse(_)), "not a Linux store");
        assert_eq!(Kind::from_name("secret-service\n"), Some(ss));
        assert_ne!(folder_tag(Path::new("/a")), folder_tag(Path::new("/b")));
        let dir = temp("kinds");
        // As the files are: the header line, then sealed bytes that are not text.
        std::fs::write(dir.join("devices-v2-production-1.bin"), [b"Orbiters keystore 1 file\n".as_slice(), &[0xff, 0xfe, 0x80, 0x00, 0xc3]].concat()).unwrap();
        std::fs::write(dir.join("devices-v2-notes-production-1.bin"), [b"Orbiters keystore 1 file\n".as_slice(), &[0x9f; 40]].concat()).unwrap();
        std::fs::write(dir.join("unrelated.bin"), b"Orbiters keystore 1 secret-service\n").unwrap();
        assert_eq!(kinds_of_files(&dir), vec![file]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Publishing never replaces: a name that exists stays as it is.
    #[test]
    fn a_new_file_is_published_only_where_nothing_is() {
        let dir = temp("new");
        let path = dir.join("marker");
        std::fs::write(&path, b"theirs").unwrap();
        assert_eq!(files::write_new(&path, b"mine").unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&path).unwrap(), b"theirs");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "its temporary file went");
        let _ = std::fs::remove_dir_all(&dir);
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
