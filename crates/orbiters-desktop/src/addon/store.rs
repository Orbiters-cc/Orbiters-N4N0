//! What of the add-on's is on this computer, per environment, in a folder of this user's alone that nothing syncs
//! (`Orbiters/N4N0 add-on/<environment>` of the local data): `state.json` (the accepted policy as it was signed, the highest time
//! and package seen, which one is installed), `packages/<digest>` (an installed package's files, its signed manifest beside them) and
//! `staging/<digest>-…` (one being fetched). Nothing of it is believed for being there: the policy and the manifest are opened again,
//! and every file is read again, each time they are gone by.

use orbiters_addon::package::decide::{Accepted, Highest, Installed, State};
use orbiters_addon::package::documents::{open_manifest, open_policy, Environment, File as Named, Keys, Manifest, Role};
use orbiters_addon::package::files::{exactly, inventory, placed, Entry};
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read as _;
use std::path::{Path, PathBuf};

/// The signed manifest, beside an installed package's files.
const MANIFEST: &str = "manifest.json";

pub struct Store {
    root: PathBuf,
    /// The folder every folder down to the store's is checked from before anything in it is removed: the app's local data
    /// folder for the real ones.
    top: PathBuf,
}

/// Orbiters' last yes to the package installed here: when (Unix milliseconds), and to whom (a digest of the member's key,
/// nothing that names them).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Granted {
    pub at: i64,
    pub member: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Written {
    /// Base64 of the accepted policy's signed file, and whether its end was seen.
    policy: Option<String>,
    ended: bool,
    seen: i64,
    highest: Option<Highest>,
    installed: Option<String>,
}

/// What was read of what is kept.
pub enum Kept {
    State(State),
    /// Nothing that can be gone by; the signed manifest of what is installed, when that can be made out.
    Lost(Option<String>),
}

fn name_of(digest: &str) -> Option<&str> {
    (digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit())).then_some(digest)
}

impl Store {
    pub fn of(environment: Environment) -> Self {
        let name = match environment {
            Environment::Dev => "dev",
            Environment::Prod => "prod",
        };
        let top = orbiters_core::paths::local_data_root();
        Self { root: top.join("N4N0 add-on").join(name), top }
    }

    /// A store at `root`, checked from its parent down.
    pub fn at(root: PathBuf) -> Self {
        let top = root.parent().map_or_else(|| root.clone(), Path::to_path_buf);
        Self { root, top }
    }

    fn granted_file(&self) -> PathBuf {
        self.root.join("granted.json")
    }

    /// The last yes kept, if any.
    pub fn granted(&self) -> Option<Granted> {
        serde_json::from_str(&orbiters_core::read_text(&self.granted_file()).ok()??).ok()
    }

    pub fn forget_grant(&self) -> std::io::Result<()> {
        self.clear(&self.granted_file())
    }

    pub fn grant_seen(&self, granted: &Granted) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.root)?;
        orbiters_core::write_atomic_private(&self.granted_file(), &serde_json::to_vec(granted).map_err(std::io::Error::other)?)
    }

    /// Nothing of it is left installed: what is kept says so (its highest version and policy stay, against a downgrade), then every
    /// package and staging folder goes, and the last yes. Read without its keys: it may be the other environment's. Whether all of it
    /// is gone.
    pub fn purge(&self) -> bool {
        let kept = orbiters_core::read_text(&self.state_file()).ok().flatten().and_then(|text| serde_json::from_str::<Written>(&text).ok());
        let mut all = true;
        if let Some(mut kept) = kept.filter(|k| k.installed.is_some()) {
            kept.installed = None;
            all &= serde_json::to_vec(&kept).map_err(std::io::Error::other).and_then(|bytes| orbiters_core::write_atomic_private(&self.state_file(), &bytes)).is_ok();
        }
        let gone = |removed: std::io::Result<()>| removed.is_ok();
        all &= gone(self.clear(&self.granted_file()));
        all &= gone(self.clear(&self.root.join("staging")));
        all &= gone(self.clear(&self.root.join("packages")));
        all
    }

    /// Removes `path`, a file or a folder of the store's, only when every folder from [`Store::top`] down to it is a real one
    /// (never a link or a junction), held while it goes, and the way there is the one it says (canonical): a link in it is
    /// removed itself, never what it leads to. Nothing outside the store is ever reached.
    fn clear(&self, path: &Path) -> std::io::Result<()> {
        let meta = match std::fs::symlink_metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            other => other?,
        };
        let refused = || std::io::Error::new(std::io::ErrorKind::PermissionDenied, "reached through a link"); // i18n: not shown (a log's)
        if !path.starts_with(&self.root) {
            return Err(refused());
        }
        let _pins = pinned_way(&self.top, path).ok_or_else(refused)?;
        let parent = path.parent().ok_or_else(refused)?;
        let (top, at) = (std::fs::canonicalize(&self.top)?, std::fs::canonicalize(parent)?);
        let below = |p: &Path, from: &Path| p.strip_prefix(from).ok().map(|r| r.to_string_lossy().to_lowercase());
        if below(&at, &top).is_none() || below(&at, &top) != below(parent, &self.top) {
            return Err(refused());
        }
        if is_reparse(&meta) {
            // The link itself, never where it leads (a junction or a link to a folder is a folder to Windows: `remove_dir`).
            return if is_folder(&meta) { std::fs::remove_dir(path) } else { std::fs::remove_file(path) };
        }
        // (`remove_dir_all` follows no link under it: each is removed itself.)
        if meta.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) }
    }

    fn state_file(&self) -> PathBuf {
        self.root.join("state.json")
    }

    pub fn package(&self, digest: &str) -> PathBuf {
        self.root.join("packages").join(digest)
    }

    /// A new place for a package to be fetched to: never one that was used, which may still be read from or written to.
    pub fn staging(&self, digest: &str) -> PathBuf {
        self.root.join("staging").join(format!("{digest}-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]))
    }

    /// The signed manifests of the packages there, each in the folder named after it.
    fn manifests(&self, keys: &Keys) -> Vec<(u32, String, String)> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(self.root.join("packages")).into_iter().flatten().flatten() {
            let Ok(bytes) = std::fs::read(entry.path().join(MANIFEST)) else { continue };
            let Some(opened) = open_manifest(&bytes, keys) else { continue };
            if entry.file_name().to_str() == Some(opened.digest.as_str()) {
                found.push((opened.value.sequence, opened.digest, STANDARD.encode(bytes)));
            }
        }
        found
    }

    pub fn read(&self, keys: &Keys) -> Kept {
        let text = match orbiters_core::read_text(&self.state_file()) {
            Ok(Some(text)) => text,
            // Nothing was ever kept here, or it is gone and packages are not.
            Ok(None) if !self.root.join("packages").is_dir() => return Kept::State(State::default()),
            _ => return self.lost(keys),
        };
        self.made_out(&text, keys).map_or_else(|| self.lost(keys), Kept::State)
    }

    fn made_out(&self, text: &str, keys: &Keys) -> Option<State> {
        let kept: Written = serde_json::from_str(text).ok()?;
        let policy = match kept.policy {
            None => None,
            Some(signed) => {
                let opened = open_policy(&STANDARD.decode(&signed).ok()?, keys)?;
                Some(Accepted { epoch: opened.value.epoch, generation: opened.value.generation, digest: opened.digest, value: opened.value, signed, ended: kept.ended })
            }
        };
        let installed = match &kept.installed {
            None => None,
            Some(digest) => {
                let bytes = std::fs::read(self.package(name_of(digest)?).join(MANIFEST)).ok()?;
                Some(Installed { package_digest: digest.clone(), manifest: STANDARD.encode(bytes) })
            }
        };
        Some(State { policy, seen: kept.seen, highest: kept.highest, installed })
    }

    fn lost(&self, keys: &Keys) -> Kept {
        Kept::Lost(self.manifests(keys).into_iter().max_by_key(|(sequence, ..)| *sequence).map(|(.., manifest)| manifest))
    }

    /// Keeps `state`, whole, flushed, before it is acted on.
    pub fn keep(&self, state: &State) -> std::io::Result<()> {
        let kept = Written {
            policy: state.policy.as_ref().map(|p| p.signed.clone()),
            ended: state.policy.as_ref().is_some_and(|p| p.ended),
            seen: state.seen,
            highest: state.highest.clone(),
            installed: state.installed.as_ref().map(|i| i.package_digest.clone()),
        };
        std::fs::create_dir_all(&self.root)?;
        orbiters_core::write_atomic_private(&self.state_file(), &serde_json::to_vec(&kept).map_err(std::io::Error::other)?)
    }

    /// Makes a staging folder.
    pub fn stage(&self, staging: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(staging.parent().unwrap_or(&self.root))?;
        std::fs::create_dir(staging)
    }

    /// A staging folder is thrown away.
    pub fn discard(&self, staging: &Path) -> std::io::Result<()> {
        self.clear(staging)
    }

    /// What an earlier run staged is never gone by, and a folder that is not the package installed is none (an installation that
    /// was interrupted before it was kept, one uninstalled or replaced). Whether all of that is gone (a running program's own
    /// file is not, until it ends).
    pub fn tidy(&self, state: &State) -> bool {
        let mut all = self.clear(&self.root.join("staging")).is_ok();
        let installed = state.installed.as_ref().map(|i| i.package_digest.as_str());
        let packages = self.root.join("packages");
        // Looked into only through real folders, held meanwhile.
        match std::fs::symlink_metadata(&packages) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return all,
            Ok(meta) if !is_reparse(&meta) && meta.is_dir() => {}
            // A link, or anything else: removed itself, never looked into.
            _ => return all && self.clear(&packages).is_ok(),
        }
        let Some(_pins) = pinned_way(&self.top, &packages.join("x")) else { return false };
        for entry in std::fs::read_dir(&packages).into_iter().flatten().flatten() {
            if entry.file_name().to_str() != installed {
                all &= self.clear(&entry.path()).is_ok();
            }
        }
        all
    }

    /// What was staged and verified, put in its place: named by its digest, never over another.
    pub fn place(&self, staged: &Path, digest: &str, manifest: &str) -> std::io::Result<()> {
        std::fs::write(staged.join(MANIFEST), STANDARD.decode(manifest).map_err(std::io::Error::other)?)?;
        let to = self.package(digest);
        std::fs::create_dir_all(to.parent().unwrap_or(&self.root))?;
        if std::fs::symlink_metadata(&to).is_ok() {
            // The very same package from before, as its name says, and never the one installed: that one is not fetched again.
            self.clear(&to)?;
        }
        std::fs::rename(staged, to)
    }

    pub fn remove(&self, digest: &str) -> std::io::Result<()> {
        self.clear(&self.package(digest))
    }

    /// The installed package's files, each read again and held as it was read: nobody writes, renames or removes one until the
    /// program runs. `None`: they are not exactly those of the manifest.
    pub fn held(&self, digest: &str, manifest: &Manifest) -> Option<Held> {
        let folder = self.package(digest);
        let mut held = Vec::new();
        let mut entries = walk(&folder, &mut |file, path| {
            let mut file = file;
            let entry = entry_of(&mut file, path);
            held.push(file);
            entry
        })
        .ok()?;
        let count = entries.len();
        entries.retain(|e| e.path != MANIFEST);
        (count == entries.len() + 1).then_some(())?;
        exactly(placed(manifest), &entries).ok()?;
        Some(Held { program: folder.join(&manifest.entry), folder, _files: held })
    }
}

/// A verified package, its files held.
pub struct Held {
    pub program: PathBuf,
    pub folder: PathBuf,
    _files: Vec<std::fs::File>,
}

/// Whether `meta` (from `symlink_metadata`) is a reparse point of any kind (a link, a junction, a mount point): never looked into.
#[cfg(windows)]
fn is_reparse(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt as _;
    meta.file_type().is_symlink() || meta.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_reparse(meta: &std::fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

/// Whether `meta` is a folder's, a link to a folder included (Windows marks those as folders; Rust's `is_dir` says no for a link).
#[cfg(windows)]
fn is_folder(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt as _;
    meta.is_dir() || meta.file_attributes() & 0x10 != 0
}

#[cfg(not(windows))]
fn is_folder(meta: &std::fs::Metadata) -> bool {
    meta.is_dir()
}

/// The real folders from `top` down to `path`'s parent, each held for as long as the result lives (Windows: none can be renamed,
/// removed or replaced meanwhile), when every one of them is a real folder, never a link or a junction. `None` otherwise.
fn pinned_way(top: &Path, path: &Path) -> Option<Vec<std::fs::File>> {
    let rel = path.strip_prefix(top).ok()?;
    let parts: Vec<_> = rel.components().collect();
    let mut pins = vec![pin(top)?];
    let mut at = top.to_path_buf();
    for part in parts.iter().take(parts.len().saturating_sub(1)) {
        if !matches!(part, std::path::Component::Normal(_)) {
            return None;
        }
        at.push(part);
        pins.push(pin(&at)?);
    }
    Some(pins)
}

/// `path` held open when it is a real folder (not a reparse point), so that nobody removes or renames it meanwhile.
#[cfg(windows)]
fn pin(path: &Path) -> Option<std::fs::File> {
    use std::os::windows::fs::{MetadataExt as _, OpenOptionsExt as _};
    const FILE_READ_ATTRIBUTES: u32 = 0x80;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    let file = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(0x1 | 0x2)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok()?;
    (meta.is_dir() && meta.file_attributes() & 0x400 == 0).then_some(file)
}

#[cfg(not(windows))]
fn pin(path: &Path) -> Option<std::fs::File> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    (meta.is_dir() && !meta.file_type().is_symlink()).then(|| std::fs::File::open(path).ok()).flatten()
}

/// Opens a file to read it, while nobody may write, rename or remove it.
fn hold(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        options.share_mode(1); // FILE_SHARE_READ
    }
    options.open(path)
}

fn entry_of(file: &mut std::fs::File, path: String) -> Option<Entry> {
    let size = file.metadata().ok()?.len();
    let mut sha = Sha256::new();
    let mut chunk = vec![0u8; 1 << 16];
    loop {
        match file.read(&mut chunk).ok()? {
            0 => break,
            n => sha.update(&chunk[..n]),
        }
    }
    Some(Entry { path, plain: one_name(file), size, sha256: sha.finalize().iter().map(|b| format!("{b:02x}")).collect() })
}

/// Whether an open file has one name on its disk (no hard link elsewhere).
#[cfg(windows)]
fn one_name(file: &std::fs::File) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is the open file's, alive for the call; the structure is ours.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle() as _), &mut info) }.is_ok() && info.nNumberOfLinks == 1
}

#[cfg(unix)]
fn one_name(file: &std::fs::File) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    file.metadata().is_ok_and(|m| m.nlink() == 1)
}

/// Every file under `folder`, opened and held. A link of any kind, or anything that is no file or folder, fails it.
fn walk(folder: &Path, each: &mut dyn FnMut(std::fs::File, String) -> Option<Entry>) -> std::io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    let mut folders = vec![(folder.to_path_buf(), String::new())];
    let bad = || std::io::Error::from(std::io::ErrorKind::InvalidData);
    while let Some((at, prefix)) = folders.pop() {
        let meta = std::fs::symlink_metadata(&at)?;
        if orbiters_projects::owned::is_link(&meta) || !meta.is_dir() {
            return Err(bad());
        }
        for entry in std::fs::read_dir(&at)? {
            let entry = entry?;
            let name = entry.file_name().into_string().map_err(|_| bad())?;
            let path = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
            let meta = std::fs::symlink_metadata(entry.path())?;
            if orbiters_projects::owned::is_link(&meta) {
                return Err(bad());
            }
            if meta.is_dir() {
                folders.push((entry.path(), path));
            } else if meta.is_file() {
                out.push(each(hold(&entry.path())?, path).ok_or_else(bad)?);
            } else {
                return Err(bad());
            }
        }
    }
    Ok(out)
}

/// Where a file of a package's is fetched to, in its staging folder.
pub fn fetched(staging: &Path, file: &Named) -> PathBuf {
    match file.role {
        // Unpacked beside the rest, and not kept.
        Role::Archive => staging.join(format!("{}.part", file.sha256)),
        _ => staging.join(&file.name),
    }
}

/// Unpacks the archive there is, if there is one, and checks the whole of what was staged against the manifest.
pub fn unpack(staging: &Path, manifest: &Manifest) -> bool {
    for file in manifest.files.iter().filter(|f| f.role == Role::Archive) {
        let archive = fetched(staging, file);
        if unzip(&archive, staging, manifest).is_err() || std::fs::remove_file(&archive).is_err() {
            return false;
        }
    }
    let entries = walk(staging, &mut |mut file, path| entry_of(&mut file, path));
    entries.is_ok_and(|entries| exactly(placed(manifest), &entries).is_ok())
}

/// Unpacks a zip to exactly the files the inventory names, and nothing else of it: a name that is none of them, a link, or more bytes
/// than it says end it.
fn unzip(archive: &Path, to: &Path, manifest: &Manifest) -> std::io::Result<()> {
    use std::io::Write as _;
    let bad = || std::io::Error::from(std::io::ErrorKind::InvalidData);
    let mut zip = zip::ZipArchive::new(std::fs::File::open(archive)?).map_err(|_| bad())?;
    let named: std::collections::HashMap<&str, u64> = inventory(manifest).map(|(path, size, _)| (path, size)).collect();
    for n in 0..zip.len() {
        let mut entry = zip.by_index(n).map_err(|_| bad())?;
        let name = entry.name().to_string();
        if entry.is_dir() {
            continue;
        }
        let size = *named.get(name.as_str()).ok_or_else(bad)?;
        let mode = entry.unix_mode().unwrap_or(0o100644);
        if mode & 0o170000 != 0o100000 && mode & 0o170000 != 0 {
            return Err(bad());
        }
        let path = to.join(&name);
        std::fs::create_dir_all(path.parent().unwrap_or(to))?;
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
        let copied = std::io::copy(&mut entry.by_ref().take(size + 1), &mut file)?;
        if copied != size {
            return Err(bad());
        }
        file.flush()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(if mode & 0o111 != 0 { 0o755 } else { 0o644 }))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[cfg(windows)]
    fn junction(link: &Path, target: &Path) {
        assert!(std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(link).arg(target).output().unwrap().status.success());
    }

    /// Review #1: what the add-on's store removes stays in its own folder. A junction where its packages are, a junction for the store
    /// itself, or one inside a package: the link goes (or nothing does), never anything it leads to.
    #[cfg(windows)]
    #[test]
    fn cleanup_never_leaves_the_add_on_s_folder() {
        let dir = std::env::temp_dir().join(format!("orbiters-addon-store-{}", uuid::Uuid::new_v4().simple()));
        let outside = dir.join("outside");
        std::fs::create_dir_all(outside.join(DIGEST)).unwrap();
        std::fs::create_dir_all(outside.join("packages").join(DIGEST)).unwrap();
        std::fs::write(outside.join("sentinel.txt"), b"keep").unwrap();
        std::fs::write(outside.join(DIGEST).join("x.txt"), b"keep").unwrap();
        std::fs::write(outside.join("packages").join(DIGEST).join("x.txt"), b"keep").unwrap();
        let intact = || outside.join("sentinel.txt").exists() && outside.join(DIGEST).join("x.txt").exists() && outside.join("packages").join(DIGEST).join("x.txt").exists();

        // Its packages folder leads elsewhere: looked into never, the link itself goes.
        let root = dir.join("a").join("dev");
        std::fs::create_dir_all(&root).unwrap();
        junction(&root.join("packages"), &outside);
        let store = Store::at(root.clone());
        let _ = store.remove(DIGEST);
        assert!(intact(), "remove");
        let _ = store.tidy(&State::default());
        assert!(intact(), "tidy");
        let _ = store.purge();
        assert!(intact() && std::fs::symlink_metadata(root.join("packages")).is_err(), "purge: the link goes, not what it leads to");

        // The store's own folder leads elsewhere: nothing is removed at all.
        std::fs::create_dir_all(dir.join("b")).unwrap();
        junction(&dir.join("b").join("dev"), &outside);
        let store = Store::at(dir.join("b").join("dev"));
        assert!(!store.purge() && store.remove(DIGEST).is_err() && !store.tidy(&State::default()));
        assert!(intact(), "through a redirected store");

        // A link inside a package that goes: the package goes, the link with it, and nothing it leads to.
        let root = dir.join("c").join("dev");
        let package = root.join("packages").join(DIGEST);
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(package.join("program.exe"), b"x").unwrap();
        junction(&package.join("inner"), &outside);
        let store = Store::at(root.clone());
        assert!(store.tidy(&State::default()));
        assert!(intact() && !package.exists(), "a link inside");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The other environment's store is emptied without its keys: no package, no staging, no last yes, nothing installed said; its
    /// highest version stays (no downgrade by switching back).
    #[test]
    fn purged_nothing_is_left_installed() {
        let dir = std::env::temp_dir().join(format!("orbiters-addon-purge-{}", uuid::Uuid::new_v4().simple()));
        let root = dir.join("add-on").join("prod");
        std::fs::create_dir_all(root.join("packages").join(DIGEST)).unwrap();
        std::fs::create_dir_all(root.join("staging").join("x")).unwrap();
        std::fs::write(root.join("packages").join(DIGEST).join("program.exe"), b"x").unwrap();
        let highest = r#"{"version":"1.2.0","sequence":4,"packageDigest":"d"}"#;
        let written = format!(r#"{{"policy":null,"ended":false,"seen":5,"highest":{highest},"installed":"{DIGEST}"}}"#);
        std::fs::write(root.join("state.json"), written).unwrap();
        let store = Store::at(root.clone());
        store.grant_seen(&Granted { at: 1, member: Some("m".into()) }).unwrap();
        assert!(store.purge());
        assert!(!root.join("packages").exists() && !root.join("staging").exists() && store.granted().is_none());
        let kept: Written = serde_json::from_str(&std::fs::read_to_string(root.join("state.json")).unwrap()).unwrap();
        assert!(kept.installed.is_none() && kept.highest.is_some() && kept.seen == 5);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
