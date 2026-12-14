//! The person's own folders, or a sandbox's stand-ins for them.
//!
//! Every program of the workspace asks for the folders of the Windows (or Mac, Linux) account through this crate, never
//! through `dirs` or the system's known-folder calls itself: a test's sandbox then reaches every one of them at once.
//!
//! The sandbox (`ORBITERS_SETUP_SANDBOX`, a folder) stands in for the whole account:
//! - `Home`, `Roaming`, `Local`, `LocalLow`, `Temp`, `Documents`, `Pictures`, `Desktop`, `Start Menu`, `Downloads`,
//!   `Videos`, `Music` and `Public` stand in for the folders of the same role;
//! - `registry.hive` stands in for the registry of the account (`orbiters_update::enter_registry_sandbox`).
//!
//! Where it is set:
//! - by a test of the real setup programs (install, update, uninstall);
//! - by the app's sandboxed service and its harness processes (`--sandbox <root>`: `<root>/account`), whose children (a
//!   setup it starts too) inherit it.
//!
//! Never set in a normal run. The environment's own folders (`USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `TEMP`, `HOME`)
//! are pointed at the same stand-ins by whoever enters the sandbox, for what reads them by name.
//!
//! The rule that nothing else asks for these folders is `orbiters-desktop`'s `sandbox_reach` test.

use std::path::PathBuf;

/// The environment variable that names the sandbox.
pub const SANDBOX_VARIABLE: &str = "ORBITERS_SETUP_SANDBOX";

/// Whether a developer's switches (`ORBITERS_DEV_INPUT`, `ORBITERS_DEV_API`) are read: in a development build, or in a
/// process the test harness sandboxed (`--sandbox`); never in the release build people run.
pub fn developer_switches() -> bool {
    developer_switches_in(cfg!(debug_assertions), sandbox().is_some())
}

fn developer_switches_in(development_build: bool, sandboxed: bool) -> bool {
    development_build || sandboxed
}

#[cfg(test)]
#[test]
fn a_release_build_reads_no_developer_switch_outside_the_harness() {
    assert!(!developer_switches_in(false, false));
    assert!(developer_switches_in(false, true) && developer_switches_in(true, false));
}

/// The sandbox standing in for the account, when one is set.
pub fn sandbox() -> Option<PathBuf> {
    std::env::var_os(SANDBOX_VARIABLE).filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn either(stand_in: &str, real: fn() -> Option<PathBuf>) -> Option<PathBuf> {
    match sandbox() {
        Some(s) => Some(s.join(stand_in)),
        None => real(),
    }
}

/// The account's home folder (`%USERPROFILE%`, `~`).
pub fn home_dir() -> Option<PathBuf> {
    either("Home", dirs::home_dir)
}

/// Roaming settings (`%APPDATA%`; `~/Library/Application Support`; `~/.config`).
pub fn config_dir() -> Option<PathBuf> {
    either("Roaming", dirs::config_dir)
}

/// Roaming data (`%APPDATA%`; `~/Library/Application Support`; `~/.local/share`).
pub fn data_dir() -> Option<PathBuf> {
    either("Roaming", dirs::data_dir)
}

/// Data of this computer only (`%LOCALAPPDATA%`; `~/Library/Application Support`; `~/.local/share`).
pub fn data_local_dir() -> Option<PathBuf> {
    either("Local", dirs::data_local_dir)
}

/// Caches (`%LOCALAPPDATA%`; `~/Library/Caches`; `~/.cache`).
pub fn cache_dir() -> Option<PathBuf> {
    either("Local", dirs::cache_dir)
}

/// The account's documents.
pub fn document_dir() -> Option<PathBuf> {
    either("Documents", dirs::document_dir)
}

/// The account's pictures.
pub fn picture_dir() -> Option<PathBuf> {
    either("Pictures", dirs::picture_dir)
}

/// The account's desktop.
pub fn desktop_dir() -> Option<PathBuf> {
    either("Desktop", dirs::desktop_dir)
}

/// The account's downloads.
pub fn download_dir() -> Option<PathBuf> {
    either("Downloads", dirs::download_dir)
}

/// The account's videos.
pub fn video_dir() -> Option<PathBuf> {
    either("Videos", dirs::video_dir)
}

/// The account's music.
pub fn audio_dir() -> Option<PathBuf> {
    either("Music", dirs::audio_dir)
}

/// The folder shared by every account of the computer.
pub fn public_dir() -> Option<PathBuf> {
    either("Public", dirs::public_dir)
}

/// The sandbox's stand-in for `%USERPROFILE%\AppData\LocalLow` (Windows' `FOLDERID_LocalAppDataLow`), when a sandbox is
/// set: the real one is `orbiters_core::paths`' own known-folder call, which asks this first.
pub fn local_low_stand_in() -> Option<PathBuf> {
    sandbox().map(|s| s.join("LocalLow"))
}

/// The sandbox's stand-in for the Start menu's programs, when a sandbox is set.
pub fn start_menu_stand_in() -> Option<PathBuf> {
    sandbox().map(|s| s.join("Start Menu"))
}

/// The environment's own names for the account's folders, and the stand-in of each in the sandbox `sandbox`: what enters
/// a sandbox points them there, for what reads a folder by its variable (and for every child it starts).
pub fn environment_stand_ins(sandbox: &std::path::Path) -> Vec<(&'static str, PathBuf)> {
    vec![
        ("USERPROFILE", sandbox.join("Home")),
        ("HOME", sandbox.join("Home")),
        ("APPDATA", sandbox.join("Roaming")),
        ("LOCALAPPDATA", sandbox.join("Local")),
        ("TEMP", sandbox.join("Temp")),
        ("TMP", sandbox.join("Temp")),
        #[cfg(unix)]
        ("TMPDIR", sandbox.join("Temp")),
        ("XDG_CONFIG_HOME", sandbox.join("Roaming")),
        ("XDG_DATA_HOME", sandbox.join("Roaming")),
        ("XDG_CACHE_HOME", sandbox.join("Local")),
    ]
}
