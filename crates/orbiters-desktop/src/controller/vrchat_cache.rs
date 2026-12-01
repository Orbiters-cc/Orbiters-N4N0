//! VRChat's caches cleaned from here, without starting VRChat (batch 1201 C, Enzo: "If possible: clean VRChat caches without
//! needing new vrchat launch. There would be a button for it in the Home tab of the desktop window and the 'All tools'
//! window in the overlay").
//!
//! Only VRChat's own cache folders, by their names, and only what is inside them (each folder stays):
//! - `Cache-WindowsPlayer`: the worlds and avatars downloaded (Unity's asset bundle cache; where VRChat's `config.json`
//!   moves it with `cache_directory`, there);
//! - `TextureCache-WindowsPlayer`, `TextureDiskCache-WindowsPlayer`: pictures (thumbnails, world and avatar images);
//! - `HTTPCache-WindowsPlayer`: web answers VRChat kept.
//!
//! Never its settings (`config.json`, `LocalAvatarData`, `LocalPlayerModerations`), its logs, its pictures, its `OSC`
//! folder, its `Avatars`, `Cookies` or anything else. All of it comes back by itself: VRChat downloads again what it needs.
//!
//! While VRChat runs, nothing is removed: it holds these files open and keeps its own index of what it has downloaded, so a
//! world or avatar it believes it has would fail to load until it restarts. The sizes are shown first, always; the clean is
//! the person's second press.

use super::{Controller, Shared};
use orbiters_core::app_log::OrLog as _;
use orbiters_i18n::{mark, tr, tr_ctx};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What a cache folder holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    WorldsAndAvatars,
    Pictures,
    Web,
}

impl Kind {
    pub fn says(self) -> &'static str {
        match self {
            Kind::WorldsAndAvatars => tr("Worlds and avatars"),
            Kind::Pictures => tr_ctx("vrchat cache", "Pictures"),
            Kind::Web => tr_ctx("vrchat cache", "Web"),
        }
    }
}

/// The folders' names, under VRChat's own folder, and what each holds.
const FOLDERS: [(&str, Kind); 4] = [
    ("Cache-WindowsPlayer", Kind::WorldsAndAvatars),
    ("TextureCache-WindowsPlayer", Kind::Pictures),
    ("TextureDiskCache-WindowsPlayer", Kind::Pictures),
    ("HTTPCache-WindowsPlayer", Kind::Web),
];

/// Where it stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    /// Not measured yet.
    #[default]
    Unknown,
    Measuring,
    Measured,
    Cleaning,
}

/// What every surface shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub state: State,
    /// Each kind's size in bytes, as last measured.
    pub sizes: Vec<(Kind, u64)>,
    /// What the last clean or measure came to, in words (none: nothing to say).
    pub said: Option<String>,
    /// The last clean went well.
    pub cleaned: bool,
}

impl Status {
    pub fn total(&self) -> u64 {
        self.sizes.iter().map(|s| s.1).sum()
    }
}

/// What a surface asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
    Measure,
    Clean,
}

pub const CLOSE_FIRST: &str = mark("Close VRChat first: it uses its cache while it runs. Nothing needs VRChat to start for this.");
pub const NOT_FOUND: &str = mark("VRChat's folder was not found on this computer.");
pub const FREED: &str = mark("{size} freed. VRChat downloads again what it needs.");
pub const PARTLY: &str = mark("{size} freed; {count} files could not be removed (in use or protected).");

/// The cache folders under VRChat's folder `data` (with `config.json`'s `cache_directory` for the worlds and avatars), the
/// ones that exist, real folders only (a link is not followed).
pub fn folders(data: &Path) -> Vec<(Kind, PathBuf)> {
    let moved = std::fs::read_to_string(data.join("config.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|config| config.get("cache_directory").and_then(|c| c.as_str()).map(PathBuf::from))
        .filter(|dir| dir.is_absolute());
    FOLDERS
        .iter()
        .map(|(name, kind)| {
            let base = if *kind == Kind::WorldsAndAvatars { moved.as_deref().unwrap_or(data) } else { data };
            (*kind, base.join(name))
        })
        .filter(|(_, path)| std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()))
        .collect()
}

/// The bytes under `path`, its links not followed.
pub fn size(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else { return 0 };
    let mut total = 0;
    for entry in entries.flatten() {
        let Ok(meta) = entry.path().symlink_metadata() else { continue };
        if meta.is_dir() {
            total += size(&entry.path());
        } else if meta.is_file() {
            total += meta.len();
        }
    }
    total
}

/// Each kind's size.
pub fn measure(folders: &[(Kind, PathBuf)]) -> Vec<(Kind, u64)> {
    let mut sizes: Vec<(Kind, u64)> = Vec::new();
    for (kind, path) in folders {
        let bytes = size(path);
        match sizes.iter_mut().find(|s| s.0 == *kind) {
            Some(s) => s.1 += bytes,
            None => sizes.push((*kind, bytes)),
        }
    }
    sizes
}

/// Removes what is inside each folder (the folders stay; a link inside is removed, never what it points to). Returns the
/// bytes freed and the files that could not be removed.
pub fn clean(folders: &[(Kind, PathBuf)]) -> (u64, usize) {
    let (mut freed, mut failed) = (0u64, 0usize);
    for (_, folder) in folders {
        let Ok(entries) = std::fs::read_dir(folder) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = path.symlink_metadata() else { continue };
            if meta.is_dir() && !meta.file_type().is_symlink() {
                let before = size(&path);
                if std::fs::remove_dir_all(&path).is_ok() {
                    freed += before;
                } else {
                    let after = size(&path);
                    freed += before.saturating_sub(after);
                    failed += 1;
                }
            } else {
                let bytes = if meta.is_file() { meta.len() } else { 0 };
                // A link (to a file or a folder) goes as a link.
                let removed = std::fs::remove_file(&path).or_else(|_| std::fs::remove_dir(&path));
                if removed.is_ok() {
                    freed += bytes;
                } else {
                    failed += 1;
                }
            }
        }
    }
    (freed, failed)
}

/// A size as people read it.
pub fn bytes_said(bytes: u64) -> String {
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.0} MB", b / MB)
    } else {
        format!("{:.0} KB", b / 1024.0)
    }
}

impl Controller {
    /// Home's or All tools' button: measures VRChat's caches, or (the person's second press) cleans them while VRChat is
    /// closed.
    pub fn vrchat_cache(self: &Shared, ask: Ask) {
        let busy = self.update(|s| {
            let busy = matches!(s.vrchat_cache.state, State::Measuring | State::Cleaning);
            if !busy {
                s.vrchat_cache.state = if ask == Ask::Clean { State::Cleaning } else { State::Measuring };
                s.vrchat_cache.said = None;
                s.vrchat_cache.cleaned = false;
            }
            busy
        });
        if busy {
            return;
        }
        let ctl = self.clone();
        std::thread::Builder::new()
            .name("vrchat-cache".into())
            .spawn(move || {
                let data = orbiters_core::paths::vrchat_log_dir();
                let found = data.as_deref().map(folders).unwrap_or_default();
                let running = { let view = ctl.view(); view.vrchat.running || !view.vrchat.runs.is_empty() };
                let (sizes, said, cleaned) = match (data, ask) {
                    (None, _) => (Vec::new(), Some(tr(NOT_FOUND).to_string()), false),
                    (Some(_), Ask::Measure) => (measure(&found), running.then(|| tr(CLOSE_FIRST).to_string()), false),
                    (Some(_), Ask::Clean) if running => (measure(&found), Some(tr(CLOSE_FIRST).to_string()), false),
                    (Some(_), Ask::Clean) => {
                        let (freed, failed) = clean(&found);
                        let said = if failed == 0 {
                            orbiters_i18n::fill(tr(FREED), &[("size", &bytes_said(freed))])
                        } else {
                            orbiters_i18n::fill(tr(PARTLY), &[("size", &bytes_said(freed)), ("count", &failed.to_string())])
                        };
                        (measure(&found), Some(said), failed == 0)
                    }
                };
                ctl.update(|s| s.vrchat_cache = Status { state: State::Measured, sizes, said, cleaned });
            })
            .or_log("a thread could not be started");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of the test's own under the system's temp folder, removed when dropped.
    struct Scratch(PathBuf);
    impl Scratch {
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A VRChat folder of its own in the test's temp folder: caches, and what must never be touched.
    fn stand_in() -> (Scratch, PathBuf) {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = Scratch(std::env::temp_dir().join(format!("orbiters-vrchat-cache-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))));
        let data = dir.path().join("VRChat");
        let write = |rel: &str, bytes: usize| {
            let path = data.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, vec![7u8; bytes]).unwrap();
        };
        write("Cache-WindowsPlayer/abc/1/__data", 4000);
        write("Cache-WindowsPlayer/abc/1/__info", 100);
        write("TextureCache-WindowsPlayer/t1", 500);
        write("HTTPCache-WindowsPlayer/h1", 50);
        write("config.json", 10);
        write("LocalAvatarData/usr_x/avtr_y", 20);
        write("OSC/usr_x/Avatars/avtr_y.json", 30);
        write("output_log_2026-12-01.txt", 40);
        write("Avatars/kept", 60);
        (dir, data)
    }

    /// Only the four cache folders are found, and their sizes by kind; cleaning removes what is inside them, keeps each
    /// folder and never touches settings, logs, OSC or avatars.
    #[test]
    fn only_vrchat_s_caches_are_measured_and_cleaned() {
        let (_dir, data) = stand_in();
        let found = folders(&data);
        let names: Vec<_> = found.iter().map(|(_, p)| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["Cache-WindowsPlayer", "TextureCache-WindowsPlayer", "HTTPCache-WindowsPlayer"]);
        assert_eq!(measure(&found), vec![(Kind::WorldsAndAvatars, 4100), (Kind::Pictures, 500), (Kind::Web, 50)]);
        assert_eq!(clean(&found), (4650, 0));
        assert_eq!(measure(&found).iter().map(|s| s.1).sum::<u64>(), 0);
        for kept in ["config.json", "LocalAvatarData/usr_x/avtr_y", "OSC/usr_x/Avatars/avtr_y.json", "output_log_2026-12-01.txt", "Avatars/kept"] {
            assert!(data.join(kept).is_file(), "{kept} kept");
        }
        for folder in ["Cache-WindowsPlayer", "TextureCache-WindowsPlayer", "HTTPCache-WindowsPlayer"] {
            assert!(data.join(folder).is_dir(), "{folder} itself stays");
        }
    }

    /// `cache_directory` in VRChat's config moves the worlds and avatars: they are found there, the rest where it was.
    #[test]
    fn a_moved_cache_is_found_where_vrchat_puts_it() {
        let (dir, data) = stand_in();
        let elsewhere = dir.path().join("Big drive");
        std::fs::create_dir_all(elsewhere.join("Cache-WindowsPlayer/x")).unwrap();
        std::fs::write(elsewhere.join("Cache-WindowsPlayer/x/__data"), vec![1u8; 900]).unwrap();
        std::fs::write(data.join("config.json"), serde_json::json!({ "cache_directory": elsewhere }).to_string()).unwrap();
        let found = folders(&data);
        assert_eq!(found[0].1, elsewhere.join("Cache-WindowsPlayer"));
        assert_eq!(measure(&found)[0], (Kind::WorldsAndAvatars, 900));
        // A relative one is not followed.
        std::fs::write(data.join("config.json"), r#"{"cache_directory":"..\\elsewhere"}"#).unwrap();
        assert_eq!(folders(&data)[0].1, data.join("Cache-WindowsPlayer"));
    }

    #[test]
    fn sizes_read_as_people_read_them() {
        assert_eq!(bytes_said(3 * 1024 * 1024 * 1024 + 300 * 1024 * 1024), "3.3 GB");
        assert_eq!(bytes_said(45 * 1024 * 1024), "45 MB");
        assert_eq!(bytes_said(2048), "2 KB");
    }
}
