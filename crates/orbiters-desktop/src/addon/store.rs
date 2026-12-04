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
        Self::at(orbiters_core::paths::local_data_root().join("N4N0 add-on").join(name))
    }

    pub fn at(root: PathBuf) -> Self {
        Self { root }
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
        match std::fs::remove_dir_all(staging) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }

    /// What an earlier run staged is never gone by, and a folder that is not the package installed is none (an installation that
    /// was interrupted before it was kept, one uninstalled or replaced). Whether all of that is gone (a running program's own
    /// file is not, until it ends).
    pub fn tidy(&self, state: &State) -> bool {
        let gone = |removed: std::io::Result<()>| !matches!(removed, Err(e) if e.kind() != std::io::ErrorKind::NotFound);
        let mut all = gone(std::fs::remove_dir_all(self.root.join("staging")));
        let installed = state.installed.as_ref().map(|i| i.package_digest.as_str());
        for entry in std::fs::read_dir(self.root.join("packages")).into_iter().flatten().flatten() {
            if entry.file_name().to_str() != installed {
                all &= gone(std::fs::remove_dir_all(entry.path()));
            }
        }
        all
    }

    /// What was staged and verified, put in its place: named by its digest, never over another.
    pub fn place(&self, staged: &Path, digest: &str, manifest: &str) -> std::io::Result<()> {
        std::fs::write(staged.join(MANIFEST), STANDARD.decode(manifest).map_err(std::io::Error::other)?)?;
        let to = self.package(digest);
        std::fs::create_dir_all(to.parent().unwrap_or(&self.root))?;
        if to.exists() {
            // The very same package from before, as its name says, and never the one installed: that one is not fetched again.
            std::fs::remove_dir_all(&to)?;
        }
        std::fs::rename(staged, to)
    }

    pub fn remove(&self, digest: &str) -> std::io::Result<()> {
        match std::fs::remove_dir_all(self.package(digest)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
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
