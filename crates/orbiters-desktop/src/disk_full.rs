//! A full disk, said once in a clear sentence that names the disk (production 12-18..12-22: three people whose disk was full
//! saw nothing, or the system's own words in the update's error, while each file that could not be written sent a report).
//! What failed counts itself as the log's line is written ([`orbiters_core::disk`]); the watchers' turn asks here.

use orbiters_core::disk::{free_space, fullest, times_full, NEARLY_FULL};
use orbiters_i18n::tr;
use orbiters_ui::format;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The person is told again no sooner than this.
const AGAIN: Duration = Duration::from_secs(6 * 3600);

/// The disk a path is on, as the person knows it.
#[cfg(not(target_os = "macos"))]
pub(crate) fn drive_of(path: &Path) -> String {
    let text = path.to_string_lossy();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text).to_string();
    Path::new(&text).components().next().map_or(text.clone(), |c| c.as_os_str().to_string_lossy().into_owned())
}

/// A disk as the Mac's Finder names it: an external one by its name, the one the system starts from by what it is.
#[cfg(target_os = "macos")]
pub(crate) fn drive_of(path: &Path) -> String {
    match path.strip_prefix("/Volumes").ok().and_then(|p| p.components().next()) {
        Some(name) => name.as_os_str().to_string_lossy().into_owned(),
        None => orbiters_i18n::tr("the startup disk").to_string(),
    }
}

/// What the person was told of it.
#[derive(Default)]
pub(crate) struct Told {
    seen: u64,
    at: Option<Instant>,
}

impl Told {
    /// What to tell now: something could not be written for want of room since the last look, a disk the app writes to
    /// (`folders`) is nearly full, and the person was not told lately.
    pub(crate) fn turn(&mut self, folders: impl FnOnce() -> Vec<PathBuf>) -> Option<String> {
        self.turn_at(Instant::now(), times_full(), folders, free_space)
    }

    fn turn_at(&mut self, now: Instant, times: u64, folders: impl FnOnce() -> Vec<PathBuf>, free: impl Fn(&Path) -> Option<u64>) -> Option<String> {
        if times == self.seen {
            return None;
        }
        self.seen = times;
        if self.at.is_some_and(|at| now.saturating_duration_since(at) < AGAIN) {
            return None;
        }
        let folder = fullest(&folders(), free)?;
        self.at = Some(now);
        Some(tr!("Orbiters - N4N0 could not save everything: {disk} is full or nearly full. Free some space on it.", disk = drive_of(&folder)))
    }
}

/// Why `need` bytes more do not fit in `folder`, when they do not; the last [`NEARLY_FULL`] is left to the system and to
/// what the app keeps. None when the system does not say how much there is.
pub(crate) fn no_room_for_update(version: &str, folder: &Path, need: u64) -> Option<String> {
    no_room(version, folder, need, free_space(folder)?)
}

fn no_room(version: &str, folder: &Path, need: u64, free: u64) -> Option<String> {
    let need = need.saturating_add(NEARLY_FULL);
    (free < need).then(|| {
        tr!("Version {version} could not be downloaded: it needs {need} free on {disk}, and {free} is left. Free some space, then check for updates again.",
            version = version, need = format::bytes(need as f64), disk = drive_of(folder), free = format::bytes(free as f64))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_disk_is_told_once_and_names_the_disk() {
        let (mut told, start) = (Told::default(), Instant::now());
        let place = if cfg!(windows) { r"D:\Orbiters" } else { "/Volumes/D:/Orbiters" };
        let folders = || vec![PathBuf::from(place)];
        let (full, room) = (|_: &Path| Some(4096u64), |_: &Path| Some(9u64 << 30));
        assert_eq!(told.turn_at(start, 0, folders, full), None, "nothing failed");
        let words = told.turn_at(start, 1, folders, full).expect("the person is told");
        if cfg!(any(windows, target_os = "macos")) {
            assert!(words.contains("D:"), "{words}");
        }
        assert_eq!(told.turn_at(start + Duration::from_secs(60), 9, folders, full), None, "told already");
        assert!(told.turn_at(start + AGAIN, 10, folders, full).is_some());
        assert_eq!(Told::default().turn_at(start, 1, folders, room), None, "it passed: there is room again");
    }

    #[test]
    fn an_update_that_does_not_fit_says_how_much_it_needs() {
        let place = Path::new(if cfg!(windows) { r"C:\Orbiters" } else { "/Orbiters" });
        assert_eq!(no_room("1.2.3", place, 100 << 20, 1 << 30), None);
        let words = no_room("1.2.3", place, 113 << 20, 60 << 20).unwrap();
        assert!(words.contains("1.2.3") && !words.contains('{'), "{words}");
    }
}
