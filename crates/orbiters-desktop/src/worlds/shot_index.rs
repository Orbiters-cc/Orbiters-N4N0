//! The screenshots' index (`screenshots.json`) as this process last read or wrote it.
//!
//! The index of 40,000 pictures is 13 MB of JSON. The page's list and the walk of the folders that goes with it each read and
//! parsed all of it, at every visit and at every walk (every 15 seconds while the page shows), to find that nothing had
//! changed. Here it is parsed once, and shared by all who need it: it is what the file holds for as long as the file is
//! the one it was read from or written to ([`FileStamp`]). Another process that writes it (the window and the service each walk
//! the folders) puts another file there, and that one is read.
//!
//! What stays in memory is this one copy, about 0.4 KB a picture (16 MB for 40,000), the same one the
//! pages' list ([`super::LIVE_PICTURES`]) and the thumbnails' dates ([`super::picture_cache`]) hold, which each had their own.

use orbiters_core::locks::*;
use orbiters_core::visited::ShotIndex;
use orbiters_core::FileStamp;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

struct Kept {
    file: PathBuf,
    stamp: FileStamp,
    index: Arc<ShotIndex>,
}

/// One for each index file: the app has one, the tests one each. Held while a file is parsed, so that whoever asks meanwhile
/// gets what comes of it instead of parsing it as well; never while one is written or a folder walked.
static KEPT: Mutex<Vec<Kept>> = Mutex::new(Vec::new());

/// What the index file holds now: parsed only when it is not the file this process read or wrote last. An index that is not
/// there, cannot be read or is damaged is an empty one, and is tried again the next time.
pub(super) fn read(file: &Path) -> Arc<ShotIndex> {
    let mut kept = KEPT.locked();
    // Asked before the file is read: one put in its place in between is read, and read again the next time.
    let stamp = FileStamp::of(file);
    if let Some(k) = kept.iter().find(|k| k.file == file && Some(k.stamp) == stamp) {
        return k.index.clone();
    }
    kept.retain(|k| k.file != file);
    #[cfg(test)]
    PARSED.locked().push(file.to_path_buf());
    let Some(index) = ShotIndex::read(file).map(Arc::new) else { return Arc::default() };
    if let Some(stamp) = stamp {
        kept.push(Kept { file: file.to_path_buf(), stamp, index: index.clone() });
    }
    index
}

/// [`read`] for a single question (N4N0's assistant): what this process has if it is up to date, else read and not kept.
pub(super) fn look(file: &Path) -> Arc<ShotIndex> {
    let kept = KEPT.locked().iter().find(|k| k.file == file).map(|k| (k.stamp, k.index.clone()));
    match kept {
        Some((stamp, index)) if FileStamp::of(file) == Some(stamp) => index,
        _ => Arc::new(ShotIndex::load(file)),
    }
}

/// Writes `index` to its file, and keeps it as what the file holds. One that could not be written is not: what it has more
/// than the file is found again by the next walk, which tries again.
pub(super) fn save(file: &Path, index: &Arc<ShotIndex>) {
    let Ok(Some(stamp)) = index.save_stamped(file) else { return };
    let mut kept = KEPT.locked();
    kept.retain(|k| k.file != file);
    kept.push(Kept { file: file.to_path_buf(), stamp, index: index.clone() });
}

/// What this process keeps of the index at `file` goes, as at another start (tests).
#[cfg(test)]
pub(super) fn forget(file: &Path) {
    KEPT.locked().retain(|k| k.file != file);
}

/// Each parse of an index file, by the file (tests).
#[cfg(test)]
static PARSED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// How many times this process parsed the index at `file` (tests).
#[cfg(test)]
pub(super) fn parses(file: &Path) -> usize {
    PARSED.locked().iter().filter(|f| *f == file).count()
}
