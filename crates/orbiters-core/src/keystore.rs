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
use crate::locks::Locked as _;
use zeroize::Zeroizing;

/// Which kind of store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dpapi,
    Keychain,
    SecretService,
    File,
    Memory,
    /// Android: an AES key of the Android Keystore that never leaves it (the app's own, through JNI).
    AndroidKeystore,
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
            Kind::AndroidKeystore => "android-keystore",
        }
    }

    pub fn from_name(name: &str) -> Option<Kind> {
        [Kind::Dpapi, Kind::Keychain, Kind::SecretService, Kind::File, Kind::Memory, Kind::AndroidKeystore].into_iter().find(|k| k.name() == name.trim())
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
        let mut kept = self.key.locked();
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

    /// How long a writer waits for the lock of a file another one holds (review H2-L): then a clear, retryable error.
    pub const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

    /// An exclusive lock on `path`, held while the file is: [`lock_within`] [`LOCK_WAIT`].
    pub fn lock(path: &Path) -> io::Result<File> {
        lock_within(path, LOCK_WAIT)
    }

    /// An exclusive lock on `path` (review H2-L): the lock file made private if missing, never truncated, opened without
    /// following a link and without waiting for anything (a FIFO there is refused, not waited on), checked to be a regular file;
    /// the lock taken without blocking, tried again until `wait` has passed, then `WouldBlock` ("busy: try again"). On Unix the
    /// name must still be that very file once locked (a lock file replaced meanwhile would let a second writer in): checked.
    pub fn lock_within(path: &Path, wait: std::time::Duration) -> io::Result<File> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let deadline = std::time::Instant::now() + wait;
        loop {
            let mut o = OpenOptions::new();
            o.create(true).truncate(false).write(true);
            private(&mut o);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::custom_flags(&mut o, libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC);
            let f = o.open(path).map_err(|e| match e.raw_os_error() {
                #[cfg(unix)]
                Some(libc::ENXIO) | Some(libc::ELOOP) => io::Error::new(io::ErrorKind::InvalidData, "the lock file is not a regular file"), // i18n: not shown (the log)
                _ => e,
            })?;
            if !f.metadata()?.is_file() {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "the lock file is not a regular file")); // i18n: not shown (the log)
            }
            match f.try_lock() {
                Ok(()) => {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::MetadataExt as _;
                        let (held, named) = (f.metadata()?, std::fs::symlink_metadata(path));
                        if !named.is_ok_and(|n| n.dev() == held.dev() && n.ino() == held.ino()) {
                            // Replaced while it was being locked: taken again by its name.
                            if std::time::Instant::now() >= deadline {
                                return Err(io::Error::new(io::ErrorKind::WouldBlock, "the lock file keeps changing: try again")); // i18n: not shown (the log)
                            }
                            continue;
                        }
                    }
                    return Ok(f);
                }
                Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(25)),
                Err(std::fs::TryLockError::WouldBlock) => {
                    return Err(io::Error::new(io::ErrorKind::WouldBlock, format!("{} is held by another program: try again", path.display()))); // i18n: not shown (the log)
                }
                Err(std::fs::TryLockError::Error(e)) => return Err(e),
            }
        }
    }

    /// A random name beside `path` (`.<name>.<tag>.<random>`), for a temporary file or an earlier version kept aside.
    pub(crate) fn beside(path: &Path, tag: &str) -> io::Result<PathBuf> {
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let mut r = [0u8; 8];
        super::random(&mut r).map_err(|e| io::Error::other(e.to_string()))?;
        Ok(path.with_file_name(format!(".{name}.{tag}.{:016x}", u64::from_le_bytes(r))))
    }

    /// A temporary file of this call's own beside `path`: created new and private under a random name (another one on a
    /// collision), so it is never someone else's file and never reached through a link planted there.
    #[cfg(not(unix))]
    fn own_temp(path: &Path) -> io::Result<(PathBuf, File)> {
        for _ in 0..32 {
            let tmp = beside(path, "tmp")?;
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

    #[cfg(not(unix))]
    fn fill(tmp: &Path, mut f: File, bytes: &[u8]) -> io::Result<()> {
        let written = f.write_all(bytes).and_then(|()| f.sync_all());
        drop(f);
        if written.is_err() {
            let _ = std::fs::remove_file(tmp);
        }
        written
    }

    /// The folder of `path` synced, so that a name just published survives a power cut (Unix; Windows' rename is durable).
    /// Best effort AFTER a publication: the name is there whatever it says (review H2-R: never reported as not written).
    #[cfg(not(unix))]
    fn sync_dir(path: &Path) {
        #[cfg(unix)]
        if let Some(dir) = path.parent() {
            let _ = File::open(dir).and_then(|d| d.sync_all());
        }
        let _ = path;
    }

    /// Publishes `bytes` at `path` only where nothing is (a hard link of a whole private file): `AlreadyExists` when anything is
    /// there, which is never replaced. A filesystem without hard links refuses (no weaker fallback). On Unix the temporary file
    /// and the link are made relative to the folder opened once (review H2 K03: no name resolved again in between).
    pub fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
        #[cfg(unix)]
        {
            write_new_at(path, bytes)
        }
        #[cfg(not(unix))]
        {
            let (tmp, f) = own_temp(path)?;
            fill(&tmp, f, bytes)?;
            let published = std::fs::hard_link(&tmp, path);
            let _ = std::fs::remove_file(&tmp);
            published?;
            sync_dir(path);
            Ok(())
        }
    }

    #[cfg(unix)]
    fn write_new_at(path: &Path, bytes: &[u8]) -> io::Result<()> {
        use std::os::unix::ffi::OsStrExt as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        use std::os::unix::io::{AsRawFd as _, FromRawFd as _};
        let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let d = OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | libc::O_CLOEXEC).open(dir)?;
        let c = |p: &Path| std::ffi::CString::new(p.file_name().unwrap_or_default().as_bytes()).map_err(|_| io::Error::other("a name with NUL")); // i18n: not shown (the log)
        let name = c(path)?;
        for _ in 0..32 {
            let tmp = c(&beside(path, "tmp")?)?;
            // SAFETY: a valid folder descriptor and a NUL-terminated name; the descriptor returned is owned by the File below.
            let fd = unsafe { libc::openat(d.as_raw_fd(), tmp.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o600 as libc::c_uint) };
            if fd < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::AlreadyExists {
                    continue;
                }
                return Err(e);
            }
            // SAFETY: just opened, owned by nothing else.
            let mut f = unsafe { File::from_raw_fd(fd) };
            // SAFETY: the same folder descriptor and two NUL-terminated names (the temporary file is this call's own).
            let unlink = || unsafe { libc::unlinkat(d.as_raw_fd(), tmp.as_ptr(), 0) };
            if let Err(e) = f.write_all(bytes).and_then(|()| f.sync_all()) {
                unlink();
                return Err(e);
            }
            drop(f);
            // SAFETY: as above.
            #[cfg(not(target_os = "android"))]
            let linked = unsafe { libc::linkat(d.as_raw_fd(), tmp.as_ptr(), d.as_raw_fd(), name.as_ptr(), 0) };
            // Android's SELinux refuses hard links in an app's own files (`avc: denied { link }`): the whole temporary file is
            // moved to the name by a rename that refuses an existing one instead — the same "only where nothing is".
            #[cfg(target_os = "android")]
            let linked = renameat_noreplace(d.as_raw_fd(), &tmp, d.as_raw_fd(), &name);
            let linked = if linked == 0 { Ok(()) } else { Err(io::Error::last_os_error()) };
            unlink();
            linked?;
            let _ = d.sync_all();
            return Ok(());
        }
        Err(io::Error::new(io::ErrorKind::AlreadyExists, "no free temporary name")) // i18n: not shown (the log)
    }

    /// `renameat2(RENAME_NOREPLACE)` on Android, through the system call (bionic has the function only from API 30, the app
    /// runs from 29; the kernel has it since 3.15).
    #[cfg(target_os = "android")]
    pub fn renameat_noreplace(from_dir: libc::c_int, from: &std::ffi::CStr, to_dir: libc::c_int, to: &std::ffi::CStr) -> libc::c_int {
        // SAFETY: valid descriptors (or AT_FDCWD) and NUL-terminated names that live for the call.
        unsafe { libc::syscall(libc::SYS_renameat2, from_dir, from.as_ptr(), to_dir, to.as_ptr(), libc::RENAME_NOREPLACE) as libc::c_int }
    }

    /// Moves `from` to `to` only where nothing is (one system operation that refuses an existing name: Linux and Android
    /// `renameat2(RENAME_NOREPLACE)`, macOS `renamex_np(RENAME_EXCL)`, Windows `MoveFileExW` without replacing). No fallback.
    pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "android"))]
        {
            use std::os::unix::ffi::OsStrExt as _;
            let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(|_| io::Error::other("a path with NUL")); // i18n: not shown (the log)
            let (f, t) = (c(from)?, c(to)?);
            #[cfg(target_os = "android")]
            let r = renameat_noreplace(libc::AT_FDCWD, &f, libc::AT_FDCWD, &t);
            #[cfg(target_os = "linux")]
            // SAFETY: two NUL-terminated paths.
            let r = unsafe { libc::renameat2(libc::AT_FDCWD, f.as_ptr(), libc::AT_FDCWD, t.as_ptr(), libc::RENAME_NOREPLACE) };
            #[cfg(target_os = "macos")]
            // SAFETY: two NUL-terminated paths.
            let r = unsafe { libc::renamex_np(f.as_ptr(), t.as_ptr(), libc::RENAME_EXCL) };
            if r == 0 {
                return Ok(());
            }
            Err(io::Error::last_os_error())
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt as _;
            let w = |p: &Path| p.as_os_str().encode_wide().chain(std::iter::once(0)).collect::<Vec<u16>>();
            let (f, t) = (w(from), w(to));
            // SAFETY: two NUL-terminated wide paths that live for the call; no flag: an existing `to` is refused.
            unsafe { windows::Win32::Storage::FileSystem::MoveFileExW(windows::core::PCWSTR(f.as_ptr()), windows::core::PCWSTR(t.as_ptr()), windows::Win32::Storage::FileSystem::MOVE_FILE_FLAGS(0)) }
                .map_err(|e| io::Error::from_raw_os_error(e.code().0 & 0xFFFF))
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "android", windows)))]
        {
            let _ = (from, to);
            Err(io::Error::new(io::ErrorKind::Unsupported, "no rename that refuses an existing name here")) // i18n: not shown (the log)
        }
    }

    /// Tests: called between the moment a writer judged the version it took out of place and its publication — where another
    /// program (one that does not take the lock) can put something at the name.
    #[cfg(test)]
    pub(crate) type Hook = Box<dyn Fn(&Path) + Send>;
    #[cfg(test)]
    pub(crate) static AT_COMMIT: std::sync::Mutex<Option<Hook>> = std::sync::Mutex::new(None);

    #[cfg(test)]
    pub(crate) fn at_commit(path: &Path) {
        if let Some(hook) = AT_COMMIT.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            hook(path);
        }
    }

    #[cfg(not(test))]
    pub(crate) fn at_commit(_: &Path) {}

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
        // Refused by the rules (`InvalidInput`), told apart from the system refusing to open it (`PermissionDenied`: asked again).
        let denied = |why: &str| io::Error::new(io::ErrorKind::InvalidInput, why.to_string());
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
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "the key's folder can be changed by other users")); // i18n: not shown (the log)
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
        Ok(self.key.locked().map(Zeroizing::new))
    }

    fn add(&self, key: &[u8; 32]) -> Result<bool, StoreError> {
        self.check()?;
        let mut kept = self.key.locked();
        if kept.is_some() {
            return Ok(false);
        }
        *kept = Some(*key);
        Ok(true)
    }

    fn delete(&self) -> Result<(), StoreError> {
        self.check()?;
        *self.key.locked() = None;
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
            Err(e) if e.kind() == std::io::ErrorKind::InvalidInput => Err(StoreError::Refused(format!("{}: {e}", self.path.display()))), // i18n: not shown (the log)
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => Err(StoreError::Damaged(format!("{}: {e}", self.path.display()))), // i18n: not shown (the log)
            Err(e) => Err(StoreError::Locked(format!("{}: {e}", self.path.display()))), // i18n: not shown (the log)
        }
    }

    fn add(&self, key: &[u8; 32]) -> Result<bool, StoreError> {
        let io = |e: std::io::Error| StoreError::Locked(format!("{}: {e}", self.path.display())); // i18n: not shown (the log)
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        // A key is made only in a folder no one else can change (review H2 K03).
        #[cfg(unix)]
        files::private_dir(&self.path).map_err(|e| StoreError::Refused(format!("{}: {e}", self.path.display())))?; // i18n: not shown (the log)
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
pub fn choose(remembered: Option<Kind>, files: &[Kind], secret_service: Result<(), StoreError>, headless: bool) -> Choice {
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
        (None, Err(StoreError::Damaged(why))) => Choice::Refuse(format!("the keyring holds something unusable: {why}")), // i18n: not shown (the log)
        // A locked keyring on a desktop (its question unanswered, timed out): not a reason to choose the file (review H2 K04).
        (None, Err(StoreError::Locked(_))) if !headless => Choice::Wait(Kind::SecretService),
        // No keyring here, or one that cannot ask anybody (a headless computer): the file, remembered from then on.
        (None, Err(_)) => Choice::Use(Kind::File, true),
    }
}

/// The stores the devices' files in `dir` name on their first line.
#[cfg(any(test, target_os = "linux"))]
fn kinds_of_files(dir: &Path) -> Result<Vec<Kind>, String> {
    // Every devices file's first line, read whole through a regular file opened without following a link or waiting (a FIFO
    // there is refused, not waited on). The folder that cannot be listed, a file that cannot be read whole, or a first line that
    // names no store: indeterminate, an error — never "no evidence" (review H2 K04).
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    let mut kinds = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        if !entry.file_name().to_str().is_some_and(|n| n.starts_with("devices-v2-") && n.ends_with(".bin")) {
            continue;
        }
        let kind = first_line_kind(&entry.path()).map_err(|e| format!("{}: {e}", entry.path().display()))?;
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    Ok(kinds)
}

/// The store a sealed file's first line names (`Orbiters keystore 1 <store>`), read whole, at most 64 bytes.
#[cfg(any(test, target_os = "linux"))]
fn first_line_kind(path: &Path) -> std::io::Result<Kind> {
    use std::io::Read as _;
    let bad = |why: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, why.to_string());
    let mut o = std::fs::OpenOptions::new();
    o.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut o, libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC);
    let mut f = o.open(path)?;
    if !f.metadata()?.is_file() {
        return Err(bad("not a regular file")); // i18n: not shown (the log)
    }
    let mut head = [0u8; 64];
    let mut n = 0;
    loop {
        if let Some(end) = head[..n].iter().position(|b| *b == b'\n') {
            let line = std::str::from_utf8(&head[..end]).map_err(|_| bad("a first line that is not text"))?; // i18n: not shown (the log)
            return line.strip_prefix("Orbiters keystore 1 ").and_then(Kind::from_name).ok_or_else(|| bad("a first line that names no store")); // i18n: not shown (the log)
        }
        if n == head.len() {
            return Err(bad("no first line")); // i18n: not shown (the log)
        }
        match f.read(&mut head[n..])? {
            0 => return Err(bad("cut short before its first line ends")), // i18n: not shown (the log)
            k => n += k,
        }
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
        // Evidence that cannot be read whole is no evidence to choose by (review H2 K04): asked again later.
        let evidence = kinds_of_files(dir).map_err(|why| StoreError::Locked(format!("the devices' files here cannot be judged now: {why}")))?; // i18n: not shown (the log)
        let known = remembered.or(evidence.first().copied());
        // Whether the Secret Service can keep a key now (a locked one is asked only on a desktop).
        let probe = if known.is_none() || known == Some(Kind::SecretService) { holder.usable() } else { Ok(()) };
        match choose(remembered, &evidence, probe, !holder.may_prompt) {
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
    #[cfg(all(target_os = "macos", any(test, feature = "test-support")))]
    if crate::paths::config_dir() == crate::paths::test_roots().config {
        static TEST: std::sync::OnceLock<Arc<dyn KeyStore>> = std::sync::OnceLock::new();
        return Ok(TEST.get_or_init(|| Arc::new(Keyed::new(MemoryHolder::default()))).clone());
    }
    static FOUND: Mutex<Option<Arc<dyn KeyStore>>> = Mutex::new(None);
    let mut found = FOUND.locked();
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
        #[cfg(any(test, feature = "test-support"))]
        if crate::paths::config_dir() == crate::paths::test_roots().config {
            return true;
        }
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

/// The earlier versions of `path` kept aside by a replacement or a removal that did not finish (a crash in its middle).
fn kept_aside(path: &Path) -> Vec<PathBuf> {
    let Some((dir, name)) = path.parent().zip(path.file_name()) else { return Vec::new() };
    let prefix = format!(".{}.prev.", name.to_string_lossy());
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&prefix))).collect()
}

/// What the file `path` sealed through `store` holds, and the version read: `Ok(None)` only when there is no file at all and
/// nothing kept aside; `Err` when anything is there that cannot be authenticated (locked, another store or key, a link,
/// damaged) — never "none". A replacement a crash cut after it took the file out of place is finished first: the one version
/// kept aside goes back to its name (several: an error naming them).
pub fn read<T: serde::de::DeserializeOwned>(store: &dyn KeyStore, path: &Path, label: &[u8]) -> anyhow::Result<Option<(T, Seen)>> {
    let bytes = match files::read_regular(path)? {
        Some(bytes) => bytes,
        None => {
            if kept_aside(path).is_empty() {
                return Ok(None);
            }
            let _held = files::lock(&lock_of(path))?;
            match (files::read_regular(path)?, kept_aside(path).as_slice()) {
                (Some(bytes), _) => bytes,
                (None, []) => return Ok(None),
                (None, [one]) => {
                    files::rename_new(one, path)?;
                    files::read_regular(path)?.ok_or_else(|| anyhow::anyhow!("{} went away again", path.display()))? // i18n: not shown (the log)
                }
                (None, several) => anyhow::bail!("{} is missing and {} earlier versions are kept beside it: left as they are", path.display(), several.len()), // i18n: not shown (the log)
            }
        }
    };
    let plain = decode(store, path, &bytes, label)?;
    Ok(Some((serde_json::from_slice(&plain)?, seen_of(&bytes))))
}

/// Takes the file at `path` out of place (one rename to a name of its own), then judges THAT file — whatever another program
/// does at `path` from then on cannot be mixed up with it (review H2 K01). `Ok(Some(aside))`: it was the version `seen`;
/// `Ok(None)`: nothing was there. Otherwise it is put back where it was (never over anything newer: then it stays kept aside,
/// and the error names it) and an error says the file changed.
fn take_out(path: &Path, seen: Seen) -> anyhow::Result<Option<PathBuf>> {
    let aside = files::beside(path, "prev")?;
    match files::rename_new(path, &aside) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let judged = files::read_regular(&aside).ok().flatten().map(|b| seen_of(&b));
    if judged == Some(seen) {
        return Ok(Some(aside));
    }
    match files::rename_new(&aside, path) {
        Ok(()) => anyhow::bail!("{} changed since it was read (restored or replaced): left as it is", path.display()), // i18n: not shown (the log)
        Err(_) => anyhow::bail!("{} changed since it was read; the version found is kept at {}", path.display(), aside.display()), // i18n: not shown (the log)
    }
}

/// Writes `value` sealed through `store`, whole or not at all, and returns the version written. `seen` is the version this
/// writer authenticated: `None` creates the file and fails if anything is there; `Some` replaces it only while it is still that
/// version — taken out of place first and judged there, the new one published only where nothing is (whatever another program
/// put at the name meanwhile stays, and so does the version taken out, kept aside). Under a lock cooperating writers take.
pub fn write<T: serde::Serialize>(store: &dyn KeyStore, path: &Path, value: &T, label: &[u8], seen: Option<Seen>) -> anyhow::Result<Seen> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let plain = Zeroizing::new(serde_json::to_vec(value)?);
    let bytes = encode(store, &plain, label)?;
    let _held = files::lock(&lock_of(path))?;
    anyhow::ensure!(kept_aside(path).is_empty() || files::read_regular(path)?.is_some(), "{} is missing and earlier versions are kept beside it: read it again first", path.display()); // i18n: not shown (the log)
    let Some(seen) = seen else {
        return match files::write_new(path, &bytes) {
            Ok(()) => Ok(seen_of(&bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => anyhow::bail!("{} exists and was not read by this writer: left as it is", path.display()), // i18n: not shown (the log)
            Err(e) => Err(e.into()),
        };
    };
    let Some(aside) = take_out(path, seen)? else { anyhow::bail!("{} went away since it was read: not made again", path.display()) }; // i18n: not shown (the log)
    files::at_commit(path);
    match files::write_new(path, &bytes) {
        Ok(()) => {
            // The version replaced was verified ours: it goes.
            let _ = std::fs::remove_file(&aside);
            Ok(seen_of(&bytes))
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            anyhow::bail!("{} was put back by another program while it was being written: left as it is; this writer's previous version is kept at {}", path.display(), aside.display()) // i18n: not shown (the log)
        }
        Err(e) => {
            // Not written: the version taken out goes back (where nothing is).
            let _ = files::rename_new(&aside, path);
            Err(e.into())
        }
    }
}

/// Removes `path` only while it is still the version `seen` (review K09, H2 K01): taken out of place and judged there first; a
/// file swapped in meanwhile is put back (or kept aside, never deleted).
pub fn remove(path: &Path, seen: Seen) -> anyhow::Result<()> {
    let _held = files::lock(&lock_of(path))?;
    if let Some(aside) = take_out(path, seen)? {
        std::fs::remove_file(aside)?;
    }
    Ok(())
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
        let h = true; // headless
        assert_eq!(choose(None, &[], Ok(()), h), Choice::Use(ss, true));
        assert_eq!(choose(None, &[], no(), h), Choice::Use(file, true));
        assert_eq!(choose(None, &[], Err(StoreError::Locked("x".into())), h), Choice::Use(file, true), "headless: the file");
        assert!(matches!(choose(None, &[], Err(StoreError::Refused("no".into())), h), Choice::Refuse(_)), "declined: never the file");
        assert_eq!(choose(Some(ss), &[], Ok(()), h), Choice::Use(ss, false));
        assert_eq!(choose(Some(ss), &[], no(), h), Choice::Wait(ss), "never the file instead");
        assert_eq!(choose(Some(file), &[], Ok(()), h), Choice::Use(file, false), "a Secret Service appearing later changes nothing");
        // The marker lost (a restore without it) during a keyring outage: the files say which, and it waits.
        assert_eq!(choose(None, &[ss], no(), h), Choice::Wait(ss));
        assert_eq!(choose(None, &[file], Ok(()), h), Choice::Use(file, true));
        assert!(matches!(choose(None, &[ss, file], Ok(()), h), Choice::Refuse(_)), "files of two stores");
        assert!(matches!(choose(Some(file), &[ss], Ok(()), h), Choice::Refuse(_)), "a marker the files contradict");
        assert!(matches!(choose(Some(Kind::Keychain), &[], Ok(()), h), Choice::Refuse(_)), "not a Linux store");
        assert_eq!(Kind::from_name("secret-service\n"), Some(ss));
        assert_ne!(folder_tag(Path::new("/a")), folder_tag(Path::new("/b")));
        let dir = temp("kinds");
        // As the files are: the header line, then sealed bytes that are not text.
        std::fs::write(dir.join("devices-v2-production-1.bin"), [b"Orbiters keystore 1 file\n".as_slice(), &[0xff, 0xfe, 0x80, 0x00, 0xc3]].concat()).unwrap();
        std::fs::write(dir.join("devices-v2-notes-production-1.bin"), [b"Orbiters keystore 1 file\n".as_slice(), &[0x9f; 40]].concat()).unwrap();
        std::fs::write(dir.join("unrelated.bin"), b"Orbiters keystore 1 secret-service\n").unwrap();
        assert_eq!(kinds_of_files(&dir).unwrap(), vec![file]);
        // Review H2 K04: indeterminate evidence is an error, never "none" — a first line naming no store, a file cut short, a
        // FIFO where a devices file should be (refused at once, not waited on).
        std::fs::write(dir.join("devices-v2-production-2.bin"), [b"something else".as_slice(), &[10]].concat()).unwrap();
        assert!(kinds_of_files(&dir).is_err(), "a first line naming no store");
        std::fs::write(dir.join("devices-v2-production-2.bin"), b"Orbiters keystore 1 secret-ser").unwrap();
        assert!(kinds_of_files(&dir).is_err(), "cut short");
        std::fs::remove_file(dir.join("devices-v2-production-2.bin")).unwrap();
        #[cfg(unix)]
        {
            let fifo = std::ffi::CString::new(dir.join("devices-v2-production-3.bin").to_string_lossy().as_bytes()).unwrap();
            // SAFETY: a NUL-terminated path.
            assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
            assert!(kinds_of_files(&dir).is_err(), "a FIFO");
        }
        let _ = std::fs::remove_dir_all(&dir);
        // A locked keyring on a desktop (its question unanswered) or a damaged one: never the file.
        assert_eq!(choose(None, &[], Err(StoreError::Locked("x".into())), false), Choice::Wait(ss), "desktop, locked: wait");
        assert!(matches!(choose(None, &[], Err(StoreError::Damaged("x".into())), true), Choice::Refuse(_)), "damaged: refused");
    }

    /// Review H2 K01: a program that does not take the lock puts a version back at the name right at the commit boundary (after
    /// the writer judged what it found, before it publishes). Nothing is written over it, and the writer's previous version is
    /// kept aside, never deleted. A crash between taking the file out of place and publishing is finished at the next read.
    #[test]
    fn a_version_put_back_at_the_moment_of_commit_is_never_written_over() {
        let dir = temp("commit");
        let path = dir.join("devices-v2-test.bin");
        let store = Keyed::new(MemoryHolder::default());
        let first = write(&store, &path, &serde_json::json!({ "n": 1 }), b"l", None).unwrap();
        let ours = std::fs::read(&path).unwrap();
        let p = path.clone();
        // (Only at this file: the tests beside it, which write theirs meanwhile, call the hook too.)
        *files::AT_COMMIT.lock().unwrap() = Some(Box::new(move |at| {
            if at == p {
                std::fs::write(&p, b"restored by another program").unwrap();
            }
        }));
        let written = write(&store, &path, &serde_json::json!({ "n": 2 }), b"l", Some(first));
        *files::AT_COMMIT.lock().unwrap() = None;
        assert!(written.is_err(), "not published over what appeared");
        assert_eq!(std::fs::read(&path).unwrap(), b"restored by another program", "left exactly as put back");
        let aside = kept_aside(&path);
        assert_eq!(aside.len(), 1);
        assert_eq!(std::fs::read(&aside[0]).unwrap(), ours, "the writer's previous version kept aside");
        // A crash right after the version was taken out of place: the name is empty, one version kept aside. Read finishes it.
        std::fs::remove_file(&path).unwrap();
        let (value, seen) = read::<serde_json::Value>(&store, &path, b"l").unwrap().expect("put back, not \"none\"");
        assert_eq!((value["n"].as_i64(), seen), (Some(1), first));
        assert!(kept_aside(&path).is_empty());
        // Removal judges the very file it took out of place.
        remove(&path, first).unwrap();
        assert!(!path.exists() && kept_aside(&path).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review H2-L: a lock another holder keeps, or a damaged lock entry, never stops a writer for ever: a bounded wait, then a
    /// clear error ("try again"); never a lock taken anyway.
    #[test]
    fn a_held_or_damaged_lock_gives_a_clear_error_in_bounded_time() {
        let dir = temp("lock");
        let path = dir.join(".x.lock");
        let held = files::lock(&path).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let p = path.clone();
        std::thread::spawn(move || {
            let _ = tx.send(files::lock_within(&p, std::time::Duration::from_millis(300)).map(|_| ()));
        });
        let got = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("an answer in bounded time");
        assert_eq!(got.unwrap_err().kind(), std::io::ErrorKind::WouldBlock, "busy: try again");
        drop(held);
        assert!(files::lock_within(&path, std::time::Duration::from_millis(300)).is_ok(), "free again");
        #[cfg(unix)]
        {
            let fifo_path = dir.join(".fifo.lock");
            let fifo = std::ffi::CString::new(fifo_path.to_string_lossy().as_bytes()).unwrap();
            // SAFETY: a NUL-terminated path.
            assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(files::lock_within(&fifo_path, std::time::Duration::from_millis(300)).map(|_| ()));
            });
            let got = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("a FIFO is not waited on");
            assert!(got.is_err(), "a FIFO is no lock");
        }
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
