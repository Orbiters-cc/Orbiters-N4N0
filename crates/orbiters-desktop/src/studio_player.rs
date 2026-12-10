//! The instant studio's player, an add-on N4N0 downloads the first time a thumbnail is taken from an avatar's build
//! (`studio-player.json`: the one version this app takes, its size and SHA-256; the app's own signed release vouches
//! for those). Installed under the app's local data, it works offline from then on.
//!
//! When it may run (the app's part of [`orbiters_projects::photoshoot::player`]): readied while the Projects page shows
//! avatars with a build, a build loaded when the pointer rests on its avatar, and stopped at once when N4N0's window is
//! closed, minimized or covered, or when VRChat runs here and N4N0 is not the window in front. The player quits on its
//! own after five minutes with nothing to do and whenever N4N0 is gone.

use orbiters_core::locks::*;
use orbiters_projects::photoshoot::player::{self, PlayerConfig};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The player this app takes.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Pin {
    pub version: String,
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
    pub unity: String,
}

const PIN: &str = include_str!("../studio-player.json");

pub fn pin() -> Pin {
    serde_json::from_str(PIN).expect("studio-player.json") // i18n: not shown (built in)
}

/// Whether this computer can have the player (Windows only; elsewhere the studio uses Unity).
pub const SUPPORTED: bool = cfg!(windows);

/// Where the player's versions are installed.
fn players_dir() -> PathBuf {
    orbiters_projects::data_dir().join("Studio").join("player")
}

/// The player's program once installed (or `ORBITERS_STUDIO_PLAYER`, a build of the player for tests).
pub fn exe() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("ORBITERS_STUDIO_PLAYER").map(PathBuf::from) {
        return path.is_file().then_some(path);
    }
    installed(&players_dir(), &pin())
}

fn installed(root: &Path, pin: &Pin) -> Option<PathBuf> {
    let folder = root.join(&pin.version);
    let marker = std::fs::read_to_string(folder.join("installed.sha256")).ok()?;
    let exe = folder.join("orbiters-studio.exe");
    (marker.trim() == pin.sha256 && exe.is_file()).then_some(exe)
}

/// The player's configuration, when installed.
pub fn config() -> Option<PlayerConfig> {
    exe().map(PlayerConfig::new)
}

/// Where the player's download stands.
#[derive(Clone, Debug, PartialEq)]
pub enum Install {
    Idle,
    Downloading { read: u64, total: u64, started: Instant },
    Unpacking,
    Ready,
    Failed(String),
}

fn install_state() -> &'static Mutex<Install> {
    static STATE: OnceLock<Mutex<Install>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(Install::Idle))
}

pub fn install_status() -> Install {
    install_state().locked().clone()
}

/// Where the player is downloaded from: `ORBITERS_STUDIO_FEED`, else the app's update feed's `studio` folder.
fn url(pin: &Pin) -> String {
    let feed = std::env::var("ORBITERS_STUDIO_FEED").ok().filter(|f| !f.trim().is_empty()).unwrap_or_else(|| format!("{}/studio", orbiters_update::feed()));
    format!("{}/{}", feed.trim_end_matches('/'), pin.file)
}

/// Downloads and installs the player in the background (once at a time); `repaint` is called as it goes.
pub fn start_install(repaint: impl Fn() + Send + Sync + 'static) {
    {
        let mut state = install_state().locked();
        if matches!(*state, Install::Downloading { .. } | Install::Unpacking) {
            return;
        }
        *state = Install::Downloading { read: 0, total: pin().bytes, started: Instant::now() };
    }
    let _ = std::thread::Builder::new().name("studio-player-install".into()).spawn(move || {
        let pin = pin();
        let result = install(&players_dir(), &pin, &url(&pin), &|read, total| {
            if let Install::Downloading { read: r, total: t, .. } = &mut *install_state().locked() {
                (*r, *t) = (read, total);
            }
            repaint();
        });
        *install_state().locked() = match result {
            Ok(()) => Install::Ready,
            Err(e) => Install::Failed(e),
        };
        repaint();
    });
}

/// The player fetched from `from` (an `http(s)` address or a local file), checked against `pin`, unpacked into
/// `root/<version>`; other versions go.
fn install(root: &Path, pin: &Pin, from: &str, progress: &dyn Fn(u64, u64)) -> Result<(), String> {
    use orbiters_i18n::tr;
    let failed = |e: &dyn std::fmt::Display| tr!("The studio could not be downloaded: {why}", why = e);
    std::fs::create_dir_all(root).map_err(|e| failed(&e))?;
    let zip_path = root.join(format!("{}.zip.part", pin.version));
    let mut hasher = Sha256::new();
    let mut read = 0u64;
    {
        use std::io::{Read, Write};
        let mut out = std::fs::File::create(&zip_path).map_err(|e| failed(&e))?;
        let mut input: Box<dyn Read> = if from.starts_with("http://") || from.starts_with("https://") {
            let agent = orbiters_core::http_agent(Some(Duration::from_secs(15)), Some(Duration::from_secs(30 * 60)));
            let response = agent.get(from).call().map_err(|e| failed(&e))?;
            Box::new(response.into_body().into_with_config().limit(pin.bytes + 1).reader())
        } else {
            Box::new(std::fs::File::open(from).map_err(|e| failed(&e))?)
        };
        let mut buffer = vec![0u8; 256 * 1024];
        loop {
            let n = input.read(&mut buffer).map_err(|e| failed(&e))?;
            if n == 0 {
                break;
            }
            read += n as u64;
            if read > pin.bytes {
                break;
            }
            hasher.update(&buffer[..n]);
            out.write_all(&buffer[..n]).map_err(|e| failed(&e))?;
            progress(read, pin.bytes);
        }
    }
    let digest = orbiters_update::hex(&hasher.finalize());
    if read != pin.bytes || digest != pin.sha256 {
        let _ = std::fs::remove_file(&zip_path);
        return Err(tr("The studio's download was not the expected file. Try again later.").into());
    }
    *install_state().locked() = Install::Unpacking;
    let staging = root.join(format!("{}.unpacking", pin.version));
    let _ = std::fs::remove_dir_all(&staging);
    let unpacked = unpack(&zip_path, &staging);
    let _ = std::fs::remove_file(&zip_path);
    unpacked.map_err(|e| failed(&e))?;
    std::fs::write(staging.join("installed.sha256"), &pin.sha256).map_err(|e| failed(&e))?;
    let folder = root.join(&pin.version);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::rename(&staging, &folder).map_err(|e| failed(&e))?;
    for other in std::fs::read_dir(root).into_iter().flatten().flatten() {
        if other.path() != folder {
            let _ = if other.path().is_dir() { std::fs::remove_dir_all(other.path()) } else { std::fs::remove_file(other.path()) };
        }
    }
    Ok(())
}

fn unpack(zip: &Path, to: &Path) -> anyhow::Result<()> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(zip)?)?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(name) = entry.enclosed_name() else { anyhow::bail!("unsafe path in the archive") }; // i18n: not shown (internal)
        let path = to.join(name);
        if entry.is_dir() {
            std::fs::create_dir_all(&path)?;
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::io::copy(&mut entry, &mut std::fs::File::create(&path)?)?;
    }
    anyhow::ensure!(to.join("orbiters-studio.exe").is_file(), "no orbiters-studio.exe in the archive"); // i18n: not shown (internal)
    Ok(())
}

/// What the app says of its window and VRChat, each frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Conditions {
    /// N4N0's window is shown (not closed to the tray, minimized or covered).
    pub window_shown: bool,
    /// VRChat runs on this computer and N4N0 is not the window in front.
    pub vrchat_busy: bool,
}

impl Conditions {
    /// Whether a player may run now (outside a studio session).
    pub fn allow(self) -> bool {
        self.window_shown && !self.vrchat_busy
    }
}

enum Hint {
    /// The conditions changed.
    Conditions(Conditions),
    /// The Projects page shows avatars with a build: the player is started.
    Warm,
    /// The pointer rests on this avatar's build: it is readied.
    Ready(PathBuf),
}

/// What readied builds said (by the bundle's path): the asset names the player found, or that it can't be opened.
pub type Readied = Arc<Mutex<std::collections::HashMap<PathBuf, Result<Vec<String>, String>>>>;

struct Policy {
    tx: Sender<Hint>,
    last: Mutex<Conditions>,
    readied: Readied,
}

fn policy() -> &'static Policy {
    static POLICY: OnceLock<Policy> = OnceLock::new();
    POLICY.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Hint>();
        let readied: Readied = Arc::default();
        let kept = Arc::clone(&readied);
        let _ = std::thread::Builder::new().name("studio-player-policy".into()).spawn(move || {
            let mut conditions = Conditions::default();
            while let Ok(hint) = rx.recv() {
                match hint {
                    Hint::Conditions(now) => {
                        conditions = now;
                        if !now.allow() && player::running() && !player::in_session() {
                            player::stop();
                        }
                    }
                    Hint::Warm if conditions.allow() => {
                        if let Some(config) = config() {
                            let _ = player::ensure(&config);
                        }
                    }
                    Hint::Ready(bundle) if conditions.allow() && !kept.locked().contains_key(&bundle) => {
                        if let Some(config) = config() {
                            let answer = player::prepare(&config, &bundle);
                            let said = match answer {
                                Ok(p) if p.ok => Ok(p.assets),
                                Ok(p) => Err(p.error),
                                // Not said by the player (it could not be asked): asked again next time.
                                Err(_) => continue,
                            };
                            kept.locked().insert(bundle, said);
                        }
                    }
                    _ => {}
                }
            }
        });
        Policy { tx, last: Mutex::new(Conditions::default()), readied }
    })
}

/// Called by the app each frame with its window's and VRChat's state; only a change is passed on.
pub fn conditions(now: Conditions) {
    if !SUPPORTED {
        return;
    }
    let p = policy();
    let mut last = p.last.locked();
    if *last != now {
        *last = now;
        let _ = p.tx.send(Hint::Conditions(now));
    }
}

/// The Projects page shows an avatar with a build (at most once a minute is passed on).
pub fn warm() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    if !SUPPORTED || exe().is_none() {
        return;
    }
    let mut last = LAST.locked();
    if last.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
        *last = Some(Instant::now());
        let _ = policy().tx.send(Hint::Warm);
    }
}

/// The pointer rests on an avatar whose build is `bundle`: the player readies it (once).
pub fn ready(bundle: &Path) {
    if !SUPPORTED || exe().is_none() {
        return;
    }
    let p = policy();
    if !p.readied.locked().contains_key(bundle) {
        let _ = p.tx.send(Hint::Ready(bundle.to_path_buf()));
    }
}

/// What readying `bundle` said, when it has been.
pub fn readied(bundle: &Path) -> Option<Result<Vec<String>, String>> {
    policy().readied.locked().get(bundle).cloned()
}

/// Readies `bundle` now, on this thread (the studio opening a build not readied before), and keeps what it said.
pub fn ready_now(config: &PlayerConfig, bundle: &Path) -> Result<Vec<String>, String> {
    if let Some(said) = readied(bundle) {
        return said;
    }
    let said = match player::prepare(config, bundle) {
        Ok(p) if p.ok => Ok(p.assets),
        Ok(p) => Err(p.error),
        Err(e) => return Err(e.to_string()),
    };
    policy().readied.locked().insert(bundle.to_path_buf(), said.clone());
    said
}

/// The first build found of each avatar the page showed (looked for off the interface's thread, again after a minute).
type Known = std::collections::HashMap<(PathBuf, String), (Instant, Option<PathBuf>)>;

fn known(target: &orbiters_projects::photoshoot::AvatarTarget) -> Option<PathBuf> {
    static KNOWN: OnceLock<(Mutex<Known>, Sender<orbiters_projects::photoshoot::AvatarTarget>)> = OnceLock::new();
    let (known, ask) = KNOWN.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<orbiters_projects::photoshoot::AvatarTarget>();
        let _ = std::thread::Builder::new().name("studio-builds".into()).spawn(move || {
            while let Ok(target) = rx.recv() {
                let key = (target.project.clone(), format!("{}|{}|{}", target.blueprint_id, target.scene, target.path));
                let found = orbiters_projects::photoshoot::builds::find(&target, &orbiters_projects::photoshoot::BuildPlaces::here()).into_iter().next().map(|b| b.bundle);
                if let Some((known, _)) = KNOWN.get() {
                    known.locked().insert(key, (Instant::now(), found));
                }
            }
        });
        (Mutex::new(Known::new()), tx)
    });
    let key = (target.project.clone(), format!("{}|{}|{}", target.blueprint_id, target.scene, target.path));
    let mut known = known.locked();
    match known.get(&key) {
        Some((at, found)) if at.elapsed() < Duration::from_secs(60) => found.clone(),
        other => {
            let found = other.and_then(|(_, f)| f.clone());
            // Asked once until it is answered: the answer's time is set when it comes.
            known.insert(key, (Instant::now(), found.clone()));
            let _ = ask.send(target.clone());
            found
        }
    }
}

/// The Projects page shows this avatar: the player is started when it has a build.
pub fn shown(target: &orbiters_projects::photoshoot::AvatarTarget) {
    if SUPPORTED && !player::in_session() && exe().is_some() && known(target).is_some() {
        warm();
    }
}

/// The pointer rests on this avatar: its build is readied.
pub fn hovered(target: &orbiters_projects::photoshoot::AvatarTarget) {
    if SUPPORTED && !player::in_session() && exe().is_some() {
        if let Some(bundle) = known(target) {
            ready(&bundle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    struct Dir(PathBuf);
    impl Dir {
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn tempdir() -> Dir {
        let d = std::env::temp_dir().join(format!("orbiters-studio-player-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    fn zip_with(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut out);
            for (name, bytes) in files {
                zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
                zip.write_all(bytes).unwrap();
            }
            zip.finish().unwrap();
        }
        out.into_inner()
    }

    #[test]
    fn the_player_is_installed_only_as_pinned() {
        let dir = tempdir();
        let bytes = zip_with(&[("orbiters-studio.exe", b"MZ"), ("orbiters-studio_Data/x.txt", b"x")]);
        let zip = dir.path().join("player.zip");
        std::fs::write(&zip, &bytes).unwrap();
        let root = dir.path().join("players");
        std::fs::create_dir_all(root.join("0.0.9")).unwrap();
        let good = Pin { version: "0.1.0".into(), file: "p.zip".into(), bytes: bytes.len() as u64, sha256: orbiters_update::hex(&Sha256::digest(&bytes)), unity: "2022.3.22f1".into() };

        let wrong = Pin { sha256: "0".repeat(64), ..good.clone() };
        assert!(install(&root, &wrong, zip.to_str().unwrap(), &|_, _| {}).is_err());
        assert!(installed(&root, &wrong).is_none() && installed(&root, &good).is_none());

        let mut steps = 0;
        let seen = std::cell::Cell::new(0u64);
        install(&root, &good, zip.to_str().unwrap(), &|read, total| {
            seen.set(read);
            assert_eq!(total, good.bytes);
        })
        .unwrap();
        steps += 1;
        assert_eq!((steps, seen.get()), (1, good.bytes));
        let exe = installed(&root, &good).unwrap();
        assert!(exe.ends_with("0.1.0/orbiters-studio.exe") || exe.ends_with("0.1.0\\orbiters-studio.exe"));
        assert!(root.join("0.1.0/orbiters-studio_Data/x.txt").is_file());
        assert!(!root.join("0.0.9").exists(), "an older version goes");
        // Another version pinned: what is here is not it.
        assert!(installed(&root, &Pin { version: "0.2.0".into(), ..good.clone() }).is_none());
    }

    #[test]
    fn an_archive_that_climbs_out_is_refused() {
        let dir = tempdir();
        let bytes = zip_with(&[("../evil.exe", b"MZ"), ("orbiters-studio.exe", b"MZ")]);
        let zip = dir.path().join("p.zip");
        std::fs::write(&zip, &bytes).unwrap();
        let root = dir.path().join("players");
        let pin = Pin { version: "0.1.0".into(), file: "p.zip".into(), bytes: bytes.len() as u64, sha256: orbiters_update::hex(&Sha256::digest(&bytes)), unity: String::new() };
        assert!(install(&root, &pin, zip.to_str().unwrap(), &|_, _| {}).is_err());
        assert!(!dir.path().join("evil.exe").exists());
    }

    #[test]
    fn the_player_may_run_only_with_the_window_shown_and_vrchat_not_in_front() {
        assert!(Conditions { window_shown: true, vrchat_busy: false }.allow());
        assert!(!Conditions { window_shown: false, vrchat_busy: false }.allow());
        assert!(!Conditions { window_shown: true, vrchat_busy: true }.allow());
        assert_eq!(pin().unity, "2022.3.22f1");
    }
}
