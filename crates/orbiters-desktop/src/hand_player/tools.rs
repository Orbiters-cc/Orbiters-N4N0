//! The two programs the hand player resolves YouTube videos with, fetched the first time a video is played:
//! yt-dlp (unpacked Windows build: no 5-10 s unpacking on every run as its one-file build has) and Deno, the JavaScript
//! runtime yt-dlp needs to answer YouTube's challenge (yt-dlp's own choice; QuickJS took 15-25 s a video where Deno takes
//! about 9, batch 1214).
//!
//! - **Pinned.** `player-tools.json` names the one version of each this app takes, its size and SHA-256; anything else is
//!   refused before it is unpacked. The app's own signed release vouches for the pin. `scripts/player_tools.py` moves it
//!   to the publishers' newest release (each file checked against the SHA-256 its publisher puts beside it).
//! - **Where.** `%LOCALAPPDATA%\Orbiters\tools\<program>\<version>\`, with an `installed.sha256` marker written last;
//!   older versions are removed once a new one is in place. Nothing is put in VRChat's folder.
//!   Apple silicon uses the universal yt-dlp executable and arm64 Deno in Application Support/Orbiters/tools.
//! - **Missing.** The first Play fetches them (about 68 MB) and says so; without a network the press says the player
//!   cannot be readied and nothing else changes.

use orbiters_core::locks::*;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Pinned {
    pub version: String,
    pub url: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Pins {
    pub yt_dlp: Pinned,
    pub deno: Pinned,
}

#[cfg(not(target_os = "macos"))]
const PIN: &str = include_str!("../../player-tools.json");
#[cfg(target_os = "macos")]
const PIN: &str = include_str!("../../player-tools-macos.json");

pub fn pins() -> Pins {
    static PINNED: OnceLock<Pins> = OnceLock::new();
    PINNED.get_or_init(|| serde_json::from_str(PIN).expect("player-tools.json")).clone() // i18n: not shown (built in)
}

/// Where the programs live (`ORBITERS_PLAYER_TOOLS` names another folder, for tests and the lab).
pub fn root() -> PathBuf {
    std::env::var_os("ORBITERS_PLAYER_TOOLS").map(PathBuf::from).unwrap_or_else(|| orbiters_core::paths::local_data_root().join("tools"))
}

/// The two programs, once both are in place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub yt_dlp: PathBuf,
    pub deno: PathBuf,
}

pub fn installed_in(root: &Path, pins: &Pins) -> Option<Installed> {
    let yt = root.join("yt-dlp").join(&pins.yt_dlp.version);
    let deno = root.join("deno").join(&pins.deno.version);
    let marked = |folder: &Path, pin: &Pinned| std::fs::read_to_string(folder.join("installed.sha256")).is_ok_and(|m| m.trim() == pin.sha256);
    #[cfg(not(target_os = "macos"))]
    let out = Installed { yt_dlp: yt.join("yt-dlp.exe"), deno: deno.join("deno.exe") };
    #[cfg(target_os = "macos")]
    let out = Installed { yt_dlp: yt.join("yt-dlp"), deno: deno.join("deno") };
    (marked(&yt, &pins.yt_dlp) && marked(&deno, &pins.deno) && out.yt_dlp.is_file() && out.deno.is_file()).then_some(out)
}

pub fn installed() -> Option<Installed> {
    installed_in(&root(), &pins())
}

/// Where readying the programs stands, for the page that waits on it.
#[derive(Clone, Debug, PartialEq)]
pub enum Readying {
    Idle,
    Downloading { read: u64, total: u64 },
    Failed(String),
}

fn readying_state() -> &'static Mutex<Readying> {
    static STATE: OnceLock<Mutex<Readying>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(Readying::Idle))
}

pub fn readying() -> Readying {
    readying_state().locked().clone()
}

static STOP: AtomicBool = AtomicBool::new(false);

/// Stops the download under way: who waits for it is told it did not finish, and Try again starts it anew.
pub fn stop() {
    STOP.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// What a stopped download ends as.
pub const STOPPED: &str = "stopped"; // i18n: not shown (log detail)

/// Makes sure both programs are there, fetching what is missing (blocking: call it from a worker). One caller fetches at
/// a time; another waits for it.
pub fn ensure() -> Result<Installed, String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.locked();
    let (root, pins) = (root(), pins());
    if let Some(done) = installed_in(&root, &pins) {
        return Ok(done);
    }
    let total = pins.yt_dlp.bytes + pins.deno.bytes;
    STOP.store(false, std::sync::atomic::Ordering::Relaxed);
    let stop = &STOP;
    *readying_state().locked() = Readying::Downloading { read: 0, total };
    let result: Result<Installed, String> = (|| {
        let agent = orbiters_core::http_agent(Some(Duration::from_secs(15)), Some(Duration::from_secs(20 * 60)));
        let have_yt = installed_folder(&root.join("yt-dlp"), &pins.yt_dlp);
        let mut done = 0u64;
        if !have_yt {
            install(&agent, &root.join("yt-dlp"), &pins.yt_dlp, stop, &mut |n| set_read(n, total))?;
        }
        done += pins.yt_dlp.bytes;
        if !installed_folder(&root.join("deno"), &pins.deno) {
            install(&agent, &root.join("deno"), &pins.deno, stop, &mut |n| set_read(done + n, total))?;
        }
        let done = installed_in(&root, &pins).ok_or_else(|| "the programs are not where they were put".to_string())?; // i18n: not shown (log detail)
        warm_up(&done.yt_dlp);
        warm_up(&done.deno);
        Ok(done)
    })();
    *readying_state().locked() = match &result {
        Ok(_) => Readying::Idle,
        Err(e) => Readying::Failed(e.clone()),
    };
    result
}

/// A program's first start is scanned by the antivirus file by file: yt-dlp's some 25 s (seen in the release build's window
/// test, batch 1214), later ones 2-3 s. Each is started once here, while the player still says it is getting ready, so that
/// the first video's "Finding the video" takes as long as later ones.
fn warm_up(program: &Path) {
    let mut command = std::process::Command::new(program);
    command.arg("--version").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let started = std::time::Instant::now();
    if let Ok(mut child) = crate::children::start_new(&mut command, orbiters_update::starts::FREE_WITHIN) {
        // At most a minute: past it, the first resolve simply waits for the rest.
        while started.elapsed() < Duration::from_secs(60) {
            if !matches!(child.try_wait(), Ok(None)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = child.kill();
        let _ = child.wait();
        let name = program.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        log_info!("[hand player] {name}'s first start took {} ms", started.elapsed().as_millis(), name = name); // i18n: not shown (log)
    }
}

fn set_read(read: u64, total: u64) {
    if let Readying::Downloading { read: r, total: t } = &mut *readying_state().locked() {
        (*r, *t) = (read, total);
    }
}

fn installed_folder(program_root: &Path, pin: &Pinned) -> bool {
    std::fs::read_to_string(program_root.join(&pin.version).join("installed.sha256")).is_ok_and(|m| m.trim() == pin.sha256)
}

/// Fetches `pin`, a program or zip (an `http(s)` address, or a local file for tests), checks it, unpacks it in `program_root/<version>`, and
/// removes other versions.
fn install(agent: &ureq::Agent, program_root: &Path, pin: &Pinned, stop: &AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<(), String> {
    use std::io::{Read, Write};
    let failed = |e: &dyn std::fmt::Display| format!("{}: {e}", pin.url); // i18n: not shown (log detail)
    std::fs::create_dir_all(program_root).map_err(|e| failed(&e))?;
    let part = program_root.join(format!("{}.part", pin.version));
    let mut hasher = Sha256::new();
    let mut read = 0u64;
    {
        let mut out = std::fs::File::create(&part).map_err(|e| failed(&e))?;
        let mut input: Box<dyn Read> = if pin.url.starts_with("https://") || pin.url.starts_with("http://") {
            let response = agent.get(&pin.url).call().map_err(|e| failed(&e))?;
            Box::new(response.into_body().into_with_config().limit(pin.bytes + 1).reader())
        } else {
            Box::new(std::fs::File::open(&pin.url).map_err(|e| failed(&e))?)
        };
        let mut buffer = vec![0u8; 256 * 1024];
        loop {
            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                drop(out);
                let _ = std::fs::remove_file(&part);
                return Err(STOPPED.into());
            }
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
            progress(read);
        }
    }
    let digest = orbiters_update::hex(&hasher.finalize());
    if read != pin.bytes || digest != pin.sha256 {
        let _ = std::fs::remove_file(&part);
        return Err(format!("{} is not the pinned file ({read} bytes, SHA-256 {digest})", pin.url)); // i18n: not shown (log detail)
    }
    let staging = program_root.join(format!("{}.unpacking", pin.version));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| failed(&e))?;
    #[cfg(not(target_os = "macos"))]
    let placed = unpack(&part, &staging).map_err(|e| failed(&e));
    #[cfg(target_os = "macos")]
    let placed = (|| -> anyhow::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        // The Mac yt-dlp release is already an executable. Deno is a zip.
        if pin.url.ends_with("/yt-dlp_macos") {
            std::fs::rename(&part, staging.join("yt-dlp"))?;
        } else {
            unpack(&part, &staging)?;
        }
        for file in ["yt-dlp", "deno"].map(|name| staging.join(name)) {
            if file.is_file() {
                std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755))?;
            }
        }
        Ok(())
    })().map_err(|e| failed(&e));
    let _ = std::fs::remove_file(&part);
    placed?;
    std::fs::write(staging.join("installed.sha256"), &pin.sha256).map_err(|e| failed(&e))?;
    let folder = program_root.join(&pin.version);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::rename(&staging, &folder).map_err(|e| failed(&e))?;
    for other in std::fs::read_dir(program_root).into_iter().flatten().flatten() {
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
        let mut out = std::fs::File::create(&path)?;
        std::io::copy(&mut entry, &mut out)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orbiters-player-tools-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn pin_of(file: &Path, version: &str) -> Pinned {
        let bytes = std::fs::read(file).unwrap();
        Pinned { version: version.into(), url: file.to_string_lossy().into(), bytes: bytes.len() as u64, sha256: orbiters_update::hex(&Sha256::digest(&bytes)) }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_tools_are_native_executable_and_removed_with_their_cache() {
        use std::os::unix::fs::PermissionsExt;
        assert!(pins().yt_dlp.url.ends_with("/yt-dlp_macos"));
        assert!(pins().deno.url.ends_with("/deno-aarch64-apple-darwin.zip"));
        let dir = temp("mac-install");
        let yt = dir.join("yt-dlp_macos");
        std::fs::write(&yt, b"program").unwrap();
        let deno = dir.join("deno.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&deno).unwrap());
        zip.start_file("deno", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b"runtime").unwrap();
        zip.finish().unwrap();
        let pins = Pins { yt_dlp: pin_of(&yt, "first"), deno: pin_of(&deno, "second") };
        let root = dir.join("tools");
        let agent = orbiters_core::http_agent(None, None);
        for (name, pin) in [("yt-dlp", &pins.yt_dlp), ("deno", &pins.deno)] {
            install(&agent, &root.join(name), pin, &AtomicBool::new(false), &mut |_| {}).unwrap();
        }
        let installed = installed_in(&root, &pins).unwrap();
        for file in [installed.yt_dlp, installed.deno] {
            assert_ne!(file.metadata().unwrap().permissions().mode() & 0o100, 0);
        }
        std::fs::write(root.join("answers-avplayer-v1.json"), b"{}").unwrap();
        std::fs::write(dir.join("hand-player-quality.txt"), b"auto").unwrap();
        assert!(crate::remove_data::remove_except(&dir, crate::remove_data::KEPT).is_empty());
        assert!(!dir.exists());
    }

    #[test]
    fn the_pinned_programs_are_the_publishers_releases() {
        let pins: Pins = serde_json::from_str(include_str!("../../player-tools.json")).unwrap();
        assert!(pins.yt_dlp.url.starts_with("https://github.com/yt-dlp/yt-dlp/releases/download/") && pins.yt_dlp.url.ends_with("/yt-dlp_win.zip"));
        assert!(pins.deno.url.starts_with("https://github.com/denoland/deno/releases/download/") && pins.deno.url.ends_with("/deno-x86_64-pc-windows-msvc.zip"));
        for p in [&pins.yt_dlp, &pins.deno] {
            assert_eq!(p.sha256.len(), 64);
            assert!(p.bytes > 1_000_000);
        }
    }

    #[test]
    fn a_pinned_archive_is_unpacked_marked_and_replaces_an_older_version() {
        let dir = temp("install");
        let zip_path = dir.join("tool.zip");
        {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
            zip.start_file("yt-dlp.exe", zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(b"program").unwrap();
            zip.start_file("_internal/base_library.zip", zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(b"library").unwrap();
            zip.finish().unwrap();
        }
        let root = dir.join("tools").join("yt-dlp");
        std::fs::create_dir_all(root.join("2020.01.01")).unwrap();
        let pin = pin_of(&zip_path, "2026.12.12");
        let agent = orbiters_core::http_agent(None, None);
        install(&agent, &root, &pin, &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert_eq!(std::fs::read(root.join("2026.12.12").join("yt-dlp.exe")).unwrap(), b"program");
        assert!(root.join("2026.12.12").join("_internal").join("base_library.zip").is_file());
        assert!(installed_folder(&root, &pin));
        assert!(!root.join("2020.01.01").exists(), "the older version goes");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_that_is_not_the_pinned_one_is_refused_and_nothing_is_installed() {
        let dir = temp("refuse");
        let exe = dir.join("deno.download");
        std::fs::write(&exe, b"not the program").unwrap();
        let mut pin = pin_of(&exe, "2.9.9");
        pin.sha256 = "0".repeat(64);
        let root = dir.join("tools").join("deno");
        let agent = orbiters_core::http_agent(None, None);
        let refused = install(&agent, &root, &pin, &AtomicBool::new(false), &mut |_| {});
        assert!(refused.is_err());
        assert!(!root.join("2.9.9").exists());
        assert!(!installed_folder(&root, &pin));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
