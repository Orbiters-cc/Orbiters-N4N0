//! Orbiters - N4N0's releases, shared by the app (which looks for updates), the setup (which installs one) and
//! `cargo xtask` (which makes and publishes them).
//!
//! - [`Release`]: one release of a channel, published as a [`SignedRelease`] at `<feed>/<channel>.json`. Its signature
//!   is checked against the release key ([`public_key`]) before anything in it is used: the server only hosts files,
//!   and cannot make an installed app run anything the release key did not sign.
//! - [`InstallRecord`]: `install.json` beside the installed programs: the version, the channel, and the files the
//!   setup put there (an update replaces those, an uninstall removes those and nothing else).
//! - [`payload`]: the programs inside the setup.
//! - [`net`]: fetching a release and its setup.

#[cfg(feature = "signing")]
use anyhow::Context as _;
#[cfg(feature = "signing")]
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

pub mod channels;
#[cfg(feature = "net")]
pub mod net;
#[cfg(feature = "payload")]
pub mod payload;
#[cfg(windows)]
pub mod at_quit;
#[cfg(windows)]
pub mod windows_start;

/// What a release and an install record are of.
pub const PRODUCT: &str = "orbiters-desktop";
/// Where releases are published: `<feed>/<channel>.json` and the setups beside it.
pub const DEFAULT_FEED: &str = "https://orbiters.cc/downloads/desktop";
/// The channel everyone follows.
pub const STABLE: &str = "stable";
/// The app's program, in the install folder.
pub const APP_EXE: &str = "orbiters-desktop.exe";
/// The setup without its payload, in the install folder: what Windows runs to uninstall.
pub const SETUP_EXE: &str = "orbiters-setup.exe";
/// The install record's file, in the install folder.
pub const RECORD_FILE: &str = "install.json";
/// The name in Windows' installed apps, the Start menu and the shortcuts.
pub const DISPLAY_NAME: &str = "Orbiters - N4N0";
pub const PUBLISHER: &str = "Orbiters";
/// The app's entry in Windows' installed apps, under `HKEY_CURRENT_USER`.
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\OrbitersDesktop";
/// The value that starts the app with Windows, under `HKEY_CURRENT_USER\<RUN_KEY>`.
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const RUN_VALUE: &str = "Orbiters - N4N0";
/// What Windows knows a file of a flow by, for this person: its end, and what opens it (batch 1239).
pub const AUTOMATION_END: &str = r"Software\Classes\.automation";
pub const AUTOMATION_CLASS: &str = "Orbiters.N4N0.Automation";
pub const AUTOMATION_KEY: &str = r"Software\Classes\Orbiters.N4N0.Automation";
/// What opens the app's own links (`orbiters-n4n0://automation/…`), for this person.
pub const LINK_KEY: &str = r"Software\Classes\orbiters-n4n0";
/// The app's key in SteamVR: its application manifest, and SteamVR's start of it among its startup overlay apps.
pub const STEAMVR_APP_KEY: &str = "cc.orbiters.n4n0";
/// What SteamVR starts with itself: the app in the tray, as Windows does.
pub const STEAMVR_ARGUMENTS: &str = "--hidden";
pub const STEAMVR_DESCRIPTION: &str = "N4N0's menu for VRChat: fast walk, YouTube, calls, 3D pictures, music and the light"; // i18n: not shown (written into the file SteamVR reads, in English)

/// The account sandbox (`orbiters_home::sandbox`, `ORBITERS_SETUP_SANDBOX`): a test of the real setup programs (install,
/// update, uninstall), or the app's sandboxed service, that must touch nothing of the person's. Its registry is then a
/// private hive in that folder ([`enter_registry_sandbox`]), and every folder of the account lies inside it. Never set in a
/// normal run.
pub fn setup_sandbox() -> Option<PathBuf> {
    orbiters_home::sandbox()
}

/// `%LOCALAPPDATA%`, or the sandbox's stand-in for it.
pub fn local_data_dir() -> Option<PathBuf> {
    orbiters_home::data_local_dir()
}

/// `%APPDATA%`, or the sandbox's stand-in for it.
pub fn roaming_data_dir() -> Option<PathBuf> {
    orbiters_home::config_dir()
}

/// From here on, this process's `HKEY_CURRENT_USER` is the private hive `<sandbox>/registry.hive` (`RegLoadAppKey`: no
/// administrator rights, nothing of the person's registry opened, nor seen by any other program), when the account
/// sandbox is set; nothing otherwise. Called first, before anything reads or writes the registry. `Ok(true)`: entered.
#[cfg(windows)]
pub fn enter_registry_sandbox() -> std::io::Result<bool> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegLoadAppKeyW, RegOverridePredefKey, HKEY, HKEY_CURRENT_USER, KEY_ALL_ACCESS};
    let Some(folder) = setup_sandbox() else { return Ok(false) };
    std::fs::create_dir_all(&folder)?;
    let hive = folder.join("registry.hive");
    let mut key = HKEY::default();
    // SAFETY: the out-handle is ours, and is kept open for the process's life (it is HKEY_CURRENT_USER from now on).
    unsafe {
        RegLoadAppKeyW(&HSTRING::from(hive.as_os_str()), &mut key, KEY_ALL_ACCESS.0, 0, None).ok().map_err(std::io::Error::other)?;
        RegOverridePredefKey(HKEY_CURRENT_USER, Some(key)).ok().map_err(std::io::Error::other)?;
    }
    Ok(true)
}

/// The app's SteamVR manifest, in its settings folder (`%APPDATA%\Orbiters\Desktop`), where SteamVR reads it from:
/// the app and the setup write it there (the install folder's files are only the setup's payload).
pub fn steamvr_manifest_path() -> Option<PathBuf> {
    roaming_data_dir().map(|d| d.join("Orbiters").join("Desktop").join("orbiters-n4n0.vrmanifest"))
}

/// The app's settings file (`orbiters_core::paths::settings_file` in the app), where the setup leaves its "Start with
/// SteamVR" for the app when SteamVR could not be told at once.
pub fn app_settings_file() -> Option<PathBuf> {
    roaming_data_dir().map(|d| d.join("Orbiters").join("Desktop").join("settings.json"))
}

/// The public half of the release key (`update-key.pub`, written by `cargo xtask keygen`).
#[cfg(feature = "signing")]
const PUBLIC_KEY_FILE: &str = include_str!("../update-key.pub");

/// The release key releases are checked against; `None` in a build without one (no update is ever trusted then).
#[cfg(feature = "signing")]
pub fn public_key() -> Option<[u8; 32]> {
    parse_public_key(PUBLIC_KEY_FILE)
}

/// The key in a `update-key.pub`: its one line that is not a `#` comment, Base64 of the 32 bytes.
#[cfg(feature = "signing")]
pub fn parse_public_key(text: &str) -> Option<[u8; 32]> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#'))?;
    base64::engine::general_purpose::STANDARD.decode(line).ok()?.try_into().ok()
}

/// The feed releases are read from: [`DEFAULT_FEED`], or `ORBITERS_UPDATE_FEED` when set (a test server; what it
/// serves is checked against the same key).
pub fn feed() -> String {
    feed_of(development())
}

/// The feed of the development environment (`development`) or of orbiters.cc, unless `ORBITERS_UPDATE_FEED` names
/// another: what [`feed`] is once the app follows that environment (read before it does, at the start: a hand-over to
/// the setup checks the download came from the environment the settings name).
pub fn feed_of(development: bool) -> String {
    std::env::var("ORBITERS_UPDATE_FEED")
        .ok()
        .map(|f| f.trim().trim_end_matches('/').to_string())
        .filter(|f| !f.is_empty())
        .unwrap_or_else(|| if development { DEVELOPMENT_FEED } else { DEFAULT_FEED }.into())
}

/// Where the development environment publishes its builds: the development server on this computer (the server
/// repository's `docker-data/downloads`, which its backend serves in development).
pub const DEVELOPMENT_FEED: &str = "http://127.0.0.1:4100/downloads/desktop";

static DEVELOPMENT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Reads releases from [`DEVELOPMENT_FEED`] (on) or [`DEFAULT_FEED`] from now on: the app's Development environment
/// switch, and `cargo xtask publish --dev`.
pub fn set_development(on: bool) {
    DEVELOPMENT.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether releases come from the development environment ([`set_development`]).
pub fn development() -> bool {
    DEVELOPMENT.load(std::sync::atomic::Ordering::Relaxed)
}

/// The folder of the feed a platform's releases are in: a Mac's programs are not Windows', and an installed app of either
/// must never hear of the other's. Windows' stay at the feed's root, where its apps have always looked.
pub const PLATFORM_FOLDER: &str = if cfg!(target_os = "macos") {
    "macos/"
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    "linux-aarch64/"
} else if cfg!(target_os = "linux") {
    "linux-x86_64/"
} else {
    ""
};

/// Where a channel's release is published.
pub fn release_url(feed: &str, channel: &str) -> String {
    format!("{}/{PLATFORM_FOLDER}{channel}.json", feed.trim_end_matches('/'))
}

/// What asks the feed for its newest nightly. orbiters.cc may offer installs an older nightly than the newest published
/// (the website's Admin → N4N0, "Nightly offered to users": its server sends that version's own signed release file at
/// `nightly.json`); with this query it sends the newest. A feed of static files ignores it and sends the newest anyway.
pub const NEWEST_QUERY: &str = "newest=1";

static EVERY_NIGHTLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Reads the newest nightly from now on, not the one the feed offers everyone ([`NEWEST_QUERY`]): the app's "Get every
/// nightly" setting, and `cargo xtask`, which checks what it publishes.
pub fn set_every_nightly(on: bool) {
    EVERY_NIGHTLY.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the newest nightly is read ([`set_every_nightly`]).
pub fn every_nightly() -> bool {
    EVERY_NIGHTLY.load(std::sync::atomic::Ordering::Relaxed)
}

/// Where an install reads a channel's release: [`release_url`], asking for the newest nightly when `every_nightly` (only the
/// nightly channel's file has a choice made on the server).
pub fn offer_url(feed: &str, channel: &str, every_nightly: bool) -> String {
    let url = release_url(feed, channel);
    if every_nightly && channel == channels::NIGHTLY {
        format!("{url}?{NEWEST_QUERY}")
    } else {
        url
    }
}

/// The application on the Mac, as the disk image and the update archive hold it.
pub const MAC_APP: &str = "Orbiters - N4N0.app"; // i18n: not shown (a file name)
/// The Mac application's bundle identifier.
pub const MAC_BUNDLE_ID: &str = "cc.orbiters.n4n0";

/// What a Mac release is downloaded as to update an install: the application, zipped with its signature whole.
pub fn mac_archive_name(version: &str) -> String {
    format!("Orbiters-N4N0-{version}-macos-arm64.zip")
}

/// What a Linux release is, to install and to update.
pub fn linux_image_name(version: &str) -> String {
    format!("Orbiters-N4N0-{version}-{}.AppImage", std::env::consts::ARCH)
}

/// What a person downloads to install it by hand.
pub fn mac_disk_image_name(version: &str) -> String {
    format!("Orbiters-N4N0-{version}-macos-arm64.dmg")
}

/// One release of a channel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    /// Always [`PRODUCT`].
    pub product: String,
    pub channel: String,
    /// Semantic version, the workspace's.
    pub version: String,
    /// When it was published (UTC, RFC 3339).
    pub released: String,
    /// The commit it was built from.
    #[serde(default)]
    pub commit: String,
    /// What changed, in Markdown: English, then each translation after its [`notes_marker`] line ([`notes_in`]).
    #[serde(default)]
    pub notes: String,
    /// The setup that installs it (and updates an install to it).
    pub installer: Artifact,
    /// The format of the data its programs keep ([`channels::DATA_FORMAT`] when it was built; 0 for releases from before):
    /// a build of a newer format is never replaced by it ([`channels::downgrade`]).
    #[serde(default)]
    pub data_format: u32,
}

/// A published file, checked against its size and SHA-256 once downloaded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    /// Relative to the feed, or a full `https://` address.
    pub url: String,
    /// Lowercase hexadecimal.
    pub sha256: String,
    pub size: u64,
}

impl Artifact {
    /// The address to download it from.
    pub fn resolve(&self, feed: &str) -> String {
        if self.url.starts_with("https://") || self.url.starts_with("http://") {
            self.url.clone()
        } else {
            format!("{}/{}", feed.trim_end_matches('/'), self.url.trim_start_matches('/'))
        }
    }
}

/// A [`Release`] as published: its JSON, exactly the bytes signed, and the Ed25519 signature of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedRelease {
    pub release: String,
    /// Base64.
    pub signature: String,
}

#[cfg(feature = "signing")]
impl SignedRelease {
    /// Signs `release` with the release key's private half (PKCS#8, as `cargo xtask keygen` writes it).
    pub fn sign(release: &Release, private_key: &[u8]) -> anyhow::Result<Self> {
        let pair = ring::signature::Ed25519KeyPair::from_pkcs8(private_key).map_err(|e| anyhow::anyhow!("not an Ed25519 private key: {e}"))?; // i18n: not shown (release signing, run by `cargo xtask release`)
        let json = serde_json::to_string_pretty(release)?;
        let signature = pair.sign(json.as_bytes());
        Ok(Self { release: json, signature: base64::engine::general_purpose::STANDARD.encode(signature.as_ref()) })
    }

    /// Another file of ours under the same key, which says itself what it is of (never a [`Release`]: that says [`PRODUCT`]).
    pub fn sign_text(text: &str, private_key: &[u8]) -> anyhow::Result<Self> {
        let pair = ring::signature::Ed25519KeyPair::from_pkcs8(private_key).map_err(|e| anyhow::anyhow!("not an Ed25519 private key: {e}"))?; // i18n: not shown (signing, run by `cargo xtask`)
        Ok(Self { release: text.into(), signature: base64::engine::general_purpose::STANDARD.encode(pair.sign(text.as_bytes()).as_ref()) })
    }

    /// The text of [`SignedRelease::sign_text`], if `key` signed it. What it is of is the reader's to check.
    pub fn text(bytes: &[u8], key: &[u8; 32]) -> Option<String> {
        let signed: SignedRelease = serde_json::from_slice(bytes).ok()?;
        let signature = base64::engine::general_purpose::STANDARD.decode(signed.signature.trim()).ok()?;
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key).verify(signed.release.as_bytes(), &signature).ok()?;
        Some(signed.release)
    }

    /// The release in a published file, once its signature checks out against `key` and it is of [`PRODUCT`] and
    /// `channel` (a release of another channel served in its place is refused, as is anything unsigned).
    pub fn open(bytes: &[u8], key: &[u8; 32], channel: &str) -> anyhow::Result<Release> {
        let signed: SignedRelease = serde_json::from_slice(bytes).with_context(|| orbiters_i18n::tr("not a signed release"))?;
        let signature = base64::engine::general_purpose::STANDARD.decode(signed.signature.trim()).with_context(|| orbiters_i18n::tr("the signature is not Base64"))?;
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
            .verify(signed.release.as_bytes(), &signature)
            .map_err(|_| anyhow::anyhow!("{}", orbiters_i18n::tr("the release is not signed with Orbiters' release key")))?;
        let release: Release = serde_json::from_str(&signed.release).with_context(|| orbiters_i18n::tr("the signed release cannot be read"))?;
        anyhow::ensure!(release.product == PRODUCT, "{}", orbiters_i18n::tr!("the release is of {product}, not Orbiters - N4N0", product = release.product));
        anyhow::ensure!(release.channel == channel, "{}", orbiters_i18n::tr!("the release is of the {other} channel, not {channel}", other = release.channel, channel = channel));
        anyhow::ensure!(semver::Version::parse(&release.version).is_ok(), "{}", orbiters_i18n::tr!("the release's version ({version}) is not a version", version = release.version));
        anyhow::ensure!(
            release.installer.sha256.len() == 64 && release.installer.sha256.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
            "{}",
            orbiters_i18n::tr("the release's installer has no SHA-256")
        );
        Ok(release)
    }
}

/// A new release key: its private half (PKCS#8) and its public half.
#[cfg(feature = "signing")]
pub fn generate_key() -> anyhow::Result<(Vec<u8>, [u8; 32])> {
    let pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).map_err(|_| anyhow::anyhow!("no randomness for a key"))?; // i18n: not shown (release signing, run by `cargo xtask keygen`)
    let public = public_key_of(pkcs8.as_ref())?;
    Ok((pkcs8.as_ref().to_vec(), public))
}

/// The public half of a private key (PKCS#8).
#[cfg(feature = "signing")]
pub fn public_key_of(private_key: &[u8]) -> anyhow::Result<[u8; 32]> {
    use ring::signature::KeyPair as _;
    let pair = ring::signature::Ed25519KeyPair::from_pkcs8(private_key).map_err(|e| anyhow::anyhow!("not an Ed25519 private key: {e}"))?; // i18n: not shown (release signing, run by `cargo xtask release`)
    pair.public_key().as_ref().try_into().context("an Ed25519 public key is 32 bytes") // i18n: not shown (release signing, run by `cargo xtask`)
}

/// Whether `candidate` is a later version than `current` (semantic versions; anything unreadable is not).
pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (semver::Version::parse(candidate), semver::Version::parse(current)) {
        (Ok(candidate), Ok(current)) => candidate > current,
        _ => false,
    }
}

/// What the setup wrote in the install folder (`install.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallRecord {
    /// Always [`PRODUCT`].
    pub product: String,
    pub version: String,
    /// The channel the app looks for updates on, when [`channel_chosen`](Self::channel_chosen); otherwise the one the
    /// feed's policy names ([`channels::effective_channel`]).
    pub channel: String,
    /// The person chose [`channel`](Self::channel) (in the setup or in Settings › Updates). Records from before the
    /// channels say no: those installs follow the feed's default (nightly, for now).
    #[serde(default)]
    pub channel_chosen: bool,
    /// The installed files, relative to the install folder with `/` between folders: what an update replaces and an
    /// uninstall removes. Nothing else in the folder is touched (it may be one the person chose, with their files).
    pub files: Vec<String>,
    pub desktop_shortcut: bool,
    pub start_with_windows: bool,
    /// The setup's "Start with SteamVR" (SteamVR is told at once when it runs, else the app tells it the next time it
    /// runs). Records of setups without the choice say no.
    #[serde(default)]
    pub start_with_steamvr: bool,
    /// When this version was installed (UTC, RFC 3339).
    pub installed: String,
    /// What the setup made outside the install folder for this install, written by every install and update (batch 1203 A):
    /// what the uninstaller removes, rather than guessing. A record of a setup from before has none, and the uninstaller then
    /// goes by its inventory of what N4N0 puts on a computer (`orbiters-setup`'s `uninstall.rs`), which it also always looks at.
    #[serde(default)]
    pub made: Vec<Made>,
    /// The app of this install has `--uninstall-cleanup` (what only it knows how to undo: its entries in other tools'
    /// settings). An older app would take that argument for an ordinary start, so the uninstaller asks it only when this says so.
    #[serde(default)]
    pub app_cleanup: bool,
}

/// One thing the setup made outside the install folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "at", rename_all = "snake_case")]
pub enum Made {
    /// A shortcut file (the Start menu's, the desktop's).
    Shortcut(String),
    /// A key of the person's registry (`HKCU\...`), made whole by the setup (Windows' installed apps entry).
    RegistryKey(String),
    /// A value of the person's registry: `key` and `value` (the start with Windows).
    RegistryValue(String, String),
    /// The app's SteamVR application manifest.
    SteamvrManifest(String),
}

/// The bytes of the file at `path`, or `None` only when it is confirmed not there. Any other failure to read it (another
/// program holding it a moment, as an antivirus or Explorer does; no access) is an error, never taken for its absence: a
/// decision made on "not there" would undo or forget what the file says.
fn read_if_there(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Sync a new draft before publishing it. The returned handle can keep a published journal exclusive to its writer.
pub fn publish_file(draft: &Path, path: &Path, bytes: &[u8], rename: impl FnOnce(&Path, &Path) -> std::io::Result<()>) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_DELETE: u32 = 4;
        options.share_mode(FILE_SHARE_DELETE);
    }
    let mut file = options.open(draft)?;
    let published = file.write_all(bytes).and_then(|()| file.sync_all()).and_then(|()| rename(draft, path));
    if let Err(error) = published {
        drop(file);
        let _ = std::fs::remove_file(draft);
        return Err(error);
    }
    Ok(file)
}

impl InstallRecord {
    /// The record in `dir`, if it holds an install: what to show, never what to decide on ([`Self::load`]).
    pub fn read(dir: &Path) -> Option<Self> {
        Self::load(dir).ok().flatten()
    }

    /// The record in `dir`: `None` when there is none, or one that is not of an install of this app; an error when it is there
    /// and could not be read now.
    pub fn load(dir: &Path) -> std::io::Result<Option<Self>> {
        let bytes = read_if_there(&dir.join(RECORD_FILE))?;
        let Some(bytes) = bytes else { return Ok(None) };
        let value: serde_json::Value = serde_json::from_slice(&bytes)?;
        if value["product"] != PRODUCT {
            return Ok(None);
        }
        Ok(Some(serde_json::from_value(value)?))
    }

    /// Writes the record in `dir` through a temporary file renamed over it: a cut write leaves the old record.
    pub fn write(&self, dir: &Path) -> std::io::Result<()> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static WRITES: AtomicU64 = AtomicU64::new(0);
        let n = WRITES.fetch_add(1, Ordering::Relaxed);
        let draft = dir.join(format!(".{RECORD_FILE}.{}-{n}.tmp", std::process::id()));
        self.publish(dir, &draft, |from, to| std::fs::rename(from, to))
    }

    /// Publish through the caller's staging directory, with the caller's move semantics.
    pub fn publish(&self, dir: &Path, draft: &Path, rename: impl FnOnce(&Path, &Path) -> std::io::Result<()>) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self)?;
        publish_file(draft, &dir.join(RECORD_FILE), &bytes, rename).map(drop)
    }

    /// The install this program runs from: its folder and record. `None` for a program that was not installed by the
    /// setup (a development build, an unpacked copy), which then never updates itself.
    pub fn of_this_program() -> Option<(PathBuf, Self)> {
        let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
        // On the Mac the install is the application itself: `Contents/MacOS` holds only code, the record is among its
        // resources, and an update replaces the whole of it.
        if cfg!(target_os = "macos") {
            let contents = dir.parent()?;
            let bundle = contents.parent()?;
            let record = Self::read(&contents.join("Resources"))?;
            return bundle.extension().is_some_and(|e| e == "app").then(|| (bundle.to_path_buf(), record));
        }
        let record = Self::read(&dir)?;
        Some((dir, record))
    }
}

/// Where the setup installs by default: `%LOCALAPPDATA%\Programs\Orbiters - N4N0`, the person's own programs
/// folder (no administrator rights, to install or to update).
pub fn default_install_dir() -> PathBuf {
    local_data_dir().unwrap_or_else(std::env::temp_dir).join("Programs").join(DISPLAY_NAME)
}

/// Where the app keeps a downloaded setup until it installs it: `%LOCALAPPDATA%\Orbiters\Desktop\updates`, beside
/// its cache (`orbiters_core::paths::cache_dir`).
pub fn updates_dir() -> PathBuf {
    local_data_dir().unwrap_or_else(std::env::temp_dir).join("Orbiters").join("Desktop").join("updates")
}

/// Where the app keeps the channel policy it accepted last, per feed (`orbiters_update::channels::remembered`): beside
/// the updates folder, not in it (that one is emptied of what it does not need).
pub fn policy_store() -> PathBuf {
    updates_dir().with_file_name("update-policy.json")
}

/// The file a release's setup is downloaded to (on the Mac, its archive).
pub fn setup_file(version: &str) -> PathBuf {
    if cfg!(target_os = "macos") {
        return updates_dir().join(mac_archive_name(version));
    }
    if cfg!(target_os = "linux") {
        return updates_dir().join(linux_image_name(version));
    }
    updates_dir().join(format!("OrbitersSetup-{version}.exe"))
}

/// The SHA-256 of a file, lowercase hexadecimal.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

/// Lowercase hexadecimal.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A relative path of the install folder (`/` between folders) as a path under `dir`; `None` for one that would land
/// outside it (absolute, a drive, `..`), which no payload or record may hold.
pub fn inside(dir: &Path, relative: &str) -> Option<PathBuf> {
    let rel = Path::new(relative);
    // A drive is only a prefix to Windows' paths: elsewhere `C:/x` would pass as a folder called `C:`.
    let normal = !relative.is_empty() && !relative.contains(':') && rel.components().all(|c| matches!(c, Component::Normal(_)));
    normal.then(|| dir.join(rel))
}

/// The line before a translation of a release's notes (batch 1216 [6]): `<!-- lang: fr -->`. Release notes are English
/// first; `cargo xtask` adds each `notes.<tag>.md` beside the notes file after such a line, so the one signed text carries
/// every language and an app of before shows the English first.
pub fn notes_marker(tag: &str) -> String {
    format!("<!-- lang: {tag} -->")
}

/// The language a line names, when it is a [`notes_marker`].
fn marker_tag(line: &str) -> Option<&str> {
    line.trim().strip_prefix("<!-- lang:")?.strip_suffix("-->").map(str::trim).filter(|t| !t.is_empty())
}

/// `english` with `translations` (language tag, notes) after their markers: what a release's notes hold.
pub fn notes_with(english: &str, translations: &[(String, String)]) -> String {
    let mut out = english.trim().to_string();
    for (tag, text) in translations {
        let text = text.trim();
        if !text.is_empty() {
            out.push_str(&format!("\n\n{}\n\n{text}", notes_marker(tag)));
        }
    }
    out
}

/// The notes in the language `tag` (`fr`, `pt-BR`; `pt` reads `pt-BR`), else the English: never the markers.
pub fn notes_in<'a>(notes: &'a str, tag: &str) -> &'a str {
    let lang = |t: &str| t.split('-').next().unwrap_or_default().to_ascii_lowercase();
    let want = lang(tag);
    let mut sections: Vec<(Option<&str>, usize, usize)> = vec![(None, 0, notes.len())];
    let mut at = 0;
    for line in notes.split_inclusive('\n') {
        if let Some(t) = marker_tag(line) {
            if let Some(last) = sections.last_mut() {
                last.2 = at;
            }
            sections.push((Some(t), at + line.len(), notes.len()));
        }
        at += line.len();
    }
    let english = sections[0];
    let chosen = sections.iter().find(|(t, ..)| t.is_some_and(|t| t.eq_ignore_ascii_case(tag))).or_else(|| sections.iter().find(|(t, ..)| t.is_some_and(|t| lang(t) == want)));
    let (_, from, to) = chosen.copied().unwrap_or(english);
    let text = notes[from..to].trim();
    if text.is_empty() { notes[english.1..english.2].trim() } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "signing")]
    fn release(channel: &str) -> Release {
        Release {
            data_format: 0,
            product: PRODUCT.into(),
            channel: channel.into(),
            version: "1.2.3".into(),
            released: "2026-10-23T12:00:00Z".into(),
            commit: "abc".into(),
            notes: "Faster.".into(),
            installer: Artifact { url: "1.2.3/OrbitersSetup-1.2.3.exe".into(), sha256: "a".repeat(64), size: 42 },
        }
    }

    #[test]
    #[cfg(feature = "signing")]
    fn a_signed_release_opens_with_its_key_only() {
        let (private, public) = generate_key().unwrap();
        let signed = SignedRelease::sign(&release(STABLE), &private).unwrap();
        let bytes = serde_json::to_vec(&signed).unwrap();
        assert_eq!(SignedRelease::open(&bytes, &public, STABLE).unwrap(), release(STABLE));

        let (_, other) = generate_key().unwrap();
        assert!(SignedRelease::open(&bytes, &other, STABLE).is_err(), "another key");
        assert!(SignedRelease::open(&bytes, &public, "beta").is_err(), "another channel");

        let mut tampered = signed.clone();
        tampered.release = tampered.release.replace("1.2.3/", "9.9.9/");
        assert!(SignedRelease::open(&serde_json::to_vec(&tampered).unwrap(), &public, STABLE).is_err(), "changed after signing");
        assert!(SignedRelease::open(b"{\"product\":\"orbiters-desktop\"}", &public, STABLE).is_err(), "unsigned");

        let list = serde_json::to_vec(&SignedRelease::sign_text("{\"what\":\"a list\"}", &private).unwrap()).unwrap();
        assert_eq!(SignedRelease::text(&list, &public).as_deref(), Some("{\"what\":\"a list\"}"));
        assert!(SignedRelease::text(&list, &other).is_none() && SignedRelease::open(&list, &public, STABLE).is_err());
    }

    #[test]
    #[cfg(feature = "signing")]
    fn a_release_needs_its_installers_hash() {
        let (private, public) = generate_key().unwrap();
        let mut r = release(STABLE);
        r.installer.sha256 = "A".repeat(64);
        let bytes = serde_json::to_vec(&SignedRelease::sign(&r, &private).unwrap()).unwrap();
        assert!(SignedRelease::open(&bytes, &public, STABLE).is_err());
    }

    #[test]
    #[cfg(feature = "signing")]
    fn the_public_key_file_is_read_past_its_comments() {
        let (private, public) = generate_key().unwrap();
        let text = format!("# comment\n\n{}\n", base64::engine::general_purpose::STANDARD.encode(public));
        assert_eq!(parse_public_key(&text), Some(public));
        assert_eq!(public_key_of(&private).unwrap(), public);
        assert_eq!(parse_public_key("# no key yet\n"), None);
        assert_eq!(parse_public_key("c2hvcnQ=\n"), None, "not 32 bytes");
    }

    #[test]
    fn versions_compare_as_semantic_versions() {
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(is_newer("0.10.0", "0.9.0"));
        assert!(is_newer("1.0.0", "1.0.0-beta.2"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.2.0"));
        assert!(!is_newer("soon", "0.1.0"));
    }

    #[test]
    fn artifacts_resolve_against_the_feed() {
        let a = Artifact { url: "1.2.3/OrbitersSetup-1.2.3.exe".into(), sha256: String::new(), size: 0 };
        assert_eq!(a.resolve("https://orbiters.cc/downloads/desktop/"), "https://orbiters.cc/downloads/desktop/1.2.3/OrbitersSetup-1.2.3.exe");
        let b = Artifact { url: "https://cdn.example/x.exe".into(), ..a };
        assert_eq!(b.resolve("https://orbiters.cc/downloads/desktop"), "https://cdn.example/x.exe");
        assert_eq!(release_url("https://orbiters.cc/downloads/desktop/", STABLE), format!("https://orbiters.cc/downloads/desktop/{PLATFORM_FOLDER}stable.json"));
        // The newest nightly is asked for only on the nightly channel, and only when wanted.
        let feed = "https://orbiters.cc/downloads/desktop";
        assert_eq!(offer_url(feed, channels::NIGHTLY, true), format!("{feed}/{PLATFORM_FOLDER}nightly.json?newest=1"));
        assert_eq!(offer_url(feed, channels::NIGHTLY, false), format!("{feed}/{PLATFORM_FOLDER}nightly.json"));
        assert_eq!(offer_url(feed, STABLE, true), format!("{feed}/{PLATFORM_FOLDER}stable.json"));
    }

    #[test]
    fn only_paths_inside_the_folder_are_accepted() {
        let dir = Path::new("C:/Programs/Orbiters");
        assert_eq!(inside(dir, "orbiters-desktop.exe"), Some(dir.join("orbiters-desktop.exe")));
        assert_eq!(inside(dir, "licenses/LICENSE.md"), Some(dir.join("licenses/LICENSE.md")));
        for bad in ["", "../x.exe", "a/../../x", "/etc/passwd", "C:/Windows/x.dll", "./x"] {
            assert_eq!(inside(dir, bad), None, "{bad}");
        }
    }

    #[test]
    fn an_install_record_round_trips() {
        let dir = std::env::temp_dir().join(format!("orbiters-update-record-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let record = InstallRecord {
            channel_chosen: false,
            product: PRODUCT.into(),
            version: "1.2.3".into(),
            channel: STABLE.into(),
            files: vec![APP_EXE.into(), SETUP_EXE.into()],
            desktop_shortcut: true,
            start_with_windows: false,
            start_with_steamvr: true,
            installed: "2026-10-23T12:00:00Z".into(),
            made: vec![Made::Shortcut(r"C:\S\Orbiters - N4N0.lnk".into()), Made::RegistryValue(RUN_KEY.into(), RUN_VALUE.into())],
            app_cleanup: true,
        };
        record.write(&dir).unwrap();
        assert_eq!(InstallRecord::read(&dir), Some(record));
        std::fs::write(dir.join(RECORD_FILE), br#"{"product":"something-else"}"#).unwrap();
        assert_eq!(InstallRecord::read(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A record of a setup from before batch 1203 (no manifest) still reads: it made nothing the uninstaller was told of.
    #[test]
    fn a_record_without_a_manifest_reads() {
        let old = r#"{"product":"orbiters-desktop","version":"0.3.1","channel":"stable","files":["orbiters-desktop.exe"],"desktop_shortcut":true,"start_with_windows":false,"installed":""}"#;
        let record: InstallRecord = serde_json::from_str(old).unwrap();
        assert!(record.made.is_empty() && !record.app_cleanup && !record.start_with_steamvr);
        let json = serde_json::to_value(Made::RegistryValue("K".into(), "V".into())).unwrap();
        assert_eq!(json, serde_json::json!({"kind": "registry_value", "at": ["K", "V"]}));
    }

    /// Batch 1216 [6]: one signed text carries the notes in every language; the app shows the person's, else English.
    #[test]
    fn notes_read_in_the_person_s_language_else_english() {
        let notes = notes_with("## New\n- English line", &[("fr".into(), "## Nouveau\n- Ligne".into()), ("pt-BR".into(), "- Linha".into()), ("ja".into(), "  ".into())]);
        assert!(notes.starts_with("## New\n- English line\n\n<!-- lang: fr -->"), "{notes}");
        assert_eq!(notes_in(&notes, "en"), "## New\n- English line");
        assert_eq!(notes_in(&notes, "fr"), "## Nouveau\n- Ligne");
        assert_eq!(notes_in(&notes, "pt-BR"), "- Linha");
        assert_eq!(notes_in(&notes, "pt"), "- Linha", "a regional tag reads its language");
        assert_eq!(notes_in(&notes, "ja"), "## New\n- English line", "no Japanese given: English");
        assert_eq!(notes_in(&notes, "es"), "## New\n- English line");
        assert_eq!(notes_in("Plain notes.", "fr"), "Plain notes.", "notes of before");
        assert!(!notes_in(&notes, "en").contains("<!--"));
    }

}
