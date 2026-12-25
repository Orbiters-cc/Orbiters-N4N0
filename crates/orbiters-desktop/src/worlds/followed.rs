//! The folders of pictures and videos followed for the other devices, where the menus, which follow them elsewhere, do not run (Linux).

use orbiters_core::locks::*;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Default)]
struct Followed {
    folders: Vec<PathBuf>,
    pictures: Vec<PathBuf>,
    read: Option<Instant>,
    /// What was told so far: the folders' notices, and what the walks found.
    seen: (Option<u64>, u64),
    walk: bool,
    moved: Option<Instant>,
}

/// Nothing more for this long: a video still being written is not hashed.
const QUIET: Duration = Duration::from_secs(4);

/// Whether a picture or video came, changed or went since the last call, and nothing more for a moment ([`crate::device_pictures::ask_changes_of`]).
pub fn changed() -> bool {
    static FOLLOWED: Mutex<Option<Followed>> = Mutex::new(None);
    let mut followed = FOLLOWED.locked();
    let f = followed.get_or_insert_with(Followed::default);
    if f.read.is_none_or(|t| t.elapsed() >= Duration::from_secs(60)) {
        let settings = orbiters_core::settings::Settings::load();
        f.folders = orbiters_core::visited::screenshot_dirs_with(&settings.picture_folders);
        f.folders.push(settings.video.dir);
        f.pictures = settings.picture_folders;
        f.read = Some(Instant::now());
        super::watch_media(f.folders.clone());
    }
    let now = (super::media_notices(&f.folders), super::picture_revision());
    if now != f.seen {
        f.walk |= now.0 != f.seen.0;
        f.moved = Some(Instant::now());
        f.seen = now;
    }
    if f.moved.is_none_or(|t| t.elapsed() < QUIET) {
        return false;
    }
    f.moved = None;
    if std::mem::take(&mut f.walk) {
        // What it finds is a change of its own, a turn or two from now.
        super::rescan_pictures(&f.pictures);
    }
    true
}
