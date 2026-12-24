//! QR codes read from the pictures the person takes (batch 1237), for an avatar without N4N0: beside the live reading of
//! VRChat's camera, for two minutes at most, every new picture VRChat takes is read, until either way finds a code. A picture's link is offered beside the camera
//! ([`super::camera_tools::Links::Found`]); that picture then goes to the Recycle Bin, unless "Keep the picture" is pressed while the note says so.
//!
//! **What may go.** A picture is the person's: one goes only when every line of [`Taken::may_go`] holds, checked again on the disk at the moment
//! it goes, and only to the Recycle Bin (`super::video_rec::recycle`, which refuses where there is none). Whatever is in doubt stays where it is.

use orbiters_core::vrchat_log::picture_file;
use std::collections::HashSet;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How long pictures are read for after a press, when none has a code.
pub const SCAN_FOR: Duration = Duration::from_secs(120);
/// How long the live reading is left to try before a picture is asked for: about two seconds, once VRChat's stream has started.
pub const LIVE_FIRST: Duration = Duration::from_millis(2500);
/// VRChat changes its camera's mode in this time, as the stream's own start allows it.
pub const MODE_TAKES: Duration = Duration::from_millis(400);
/// The live reading gets the camera back after this long when the picture asked for did not come.
pub const LENT_FOR: Duration = Duration::from_secs(5);
/// How long the note offers to keep the picture before it goes.
pub const KEEP_FOR: Duration = Duration::from_secs(12);
/// How often VRChat's log is looked at meanwhile, and how long a picture it names is waited for.
pub const POLL: Duration = Duration::from_millis(250);
pub const WRITTEN_WITHIN: Duration = Duration::from_secs(10);
/// A picture larger than this is not read: VRChat's largest are far smaller.
const MOST_BYTES: u64 = 200 * 1024 * 1024;
/// A clock's coarseness: a file this little older than the scan's beginning may still be new.
const CLOCK_SLACK: Duration = Duration::from_secs(2);

/// Why a picture stays (for the log and the tests; the person is told that it stays).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stays {
    NoLink,
    NotVrchatsFolder,
    NotAPictureOfIts,
    WasThere,
    NotAPlainFile,
    Changed,
    Gone,
}

/// Where the scan began: VRChat's picture folders and what was in them, and the end of its log.
#[derive(Debug)]
pub struct Scan {
    /// The folders a picture taken now lands in, with the names already there.
    folders: Vec<(PathBuf, HashSet<String>)>,
    log: PathBuf,
    /// What of the log was read; the start of a line not yet whole.
    read_to: u64,
    rest: Vec<u8>,
    began: SystemTime,
}

/// A picture taken while scanning, as it was when it was read.
#[derive(Clone, Debug, PartialEq)]
pub struct Taken {
    pub path: PathBuf,
    size: u64,
    modified: Option<SystemTime>,
    sha256: String,
    /// The web links of its codes.
    pub links: Vec<String>,
    /// A code was read in it, whatever it holds.
    pub code: bool,
}

/// `VRChat_2026-12-24_16-02-03.456_3840x2160.png` and nothing else: a name anything added to is not VRChat's own any more.
fn vrchats_name(name: &str) -> bool {
    let shape = |text: &str, like: &str| text.len() == like.len() && text.bytes().zip(like.bytes()).all(|(c, l)| if l == b'0' { c.is_ascii_digit() } else { c == l });
    let Some(rest) = name.strip_prefix("VRChat_").and_then(|r| r.strip_suffix(".png")) else { return false };
    let Some((when, size)) = rest.rsplit_once('_') else { return false };
    let number = |n: &str| (1..=5).contains(&n.len()) && n.bytes().all(|c| c.is_ascii_digit());
    shape(when, "0000-00-00_00-00-00.000") && size.split_once('x').is_some_and(|(w, h)| number(w) && number(h))
}

/// A plain file, not a link to another nor something a cloud drive or a junction stands in for.
fn plain(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        const REPARSE_POINT: u32 = 0x400;
        const READ_ONLY: u32 = 0x1;
        if meta.file_attributes() & (REPARSE_POINT | READ_ONLY) != 0 {
            return false;
        }
    }
    meta.file_type().is_file()
}

impl Scan {
    /// From now: `pictures` are the folders VRChat saves to (each month's own folder in them), `month` this month as VRChat names it (`2026-12`).
    /// None when the log cannot be read: nothing would say which pictures are VRChat's.
    pub fn begin(pictures: &[PathBuf], month: &str, log: &Path) -> Option<Self> {
        // Before the names are listed: what is taken from here on is new.
        let began = SystemTime::now();
        let read_to = std::fs::metadata(log).ok()?.len();
        let mut folders = Vec::new();
        for folder in pictures.iter().flat_map(|p| [p.clone(), p.join(month)]) {
            // A folder that is not there yet has nothing in it. One that cannot be listed is not looked in at all.
            let names = match std::fs::read_dir(&folder) {
                Ok(list) => list.map(|e| e.map(|e| e.file_name().to_string_lossy().to_lowercase())).collect::<Result<HashSet<_>, _>>().ok(),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(HashSet::new()),
                Err(_) => None,
            };
            folders.extend(names.map(|names| (folder, names)));
        }
        Some(Self { folders, log: log.to_path_buf(), read_to, rest: Vec::new(), began })
    }

    /// The pictures VRChat's log names since the last call, in the order they were taken.
    pub fn named(&mut self) -> Vec<PathBuf> {
        let fresh = (|| -> std::io::Result<Vec<u8>> {
            let mut file = std::fs::File::open(&self.log)?;
            file.seek(SeekFrom::Start(self.read_to))?;
            let mut fresh = Vec::new();
            file.take(8 << 20).read_to_end(&mut fresh)?;
            Ok(fresh)
        })()
        .unwrap_or_default();
        self.read_to += fresh.len() as u64;
        self.rest.extend(fresh);
        let Some(end) = self.rest.iter().rposition(|c| *c == b'\n') else { return Vec::new() };
        let lines: Vec<u8> = self.rest.drain(..=end).collect();
        lines.split(|c| *c == b'\n').filter_map(picture_file).map(PathBuf::from).collect()
    }

    /// Whether `path` is a picture VRChat took since the scan began, in a folder of its own: only such a one is read, or may go.
    pub fn is_new(&self, path: &Path) -> Result<(), Stays> {
        let name = path.file_name().and_then(|n| n.to_str()).ok_or(Stays::NotAPictureOfIts)?;
        if !vrchats_name(name) {
            return Err(Stays::NotAPictureOfIts);
        }
        // The very folder, not one that reads the same through `..`.
        let folder = path.parent().ok_or(Stays::NotVrchatsFolder)?;
        let same = |a: &Path| a.components().eq(folder.components()) || (cfg!(windows) && a.to_string_lossy().replace('/', "\\").eq_ignore_ascii_case(&folder.to_string_lossy().replace('/', "\\")));
        let (_, names) = self.folders.iter().find(|(f, _)| same(f)).ok_or(Stays::NotVrchatsFolder)?;
        if names.contains(&name.to_lowercase()) {
            return Err(Stays::WasThere);
        }
        let meta = std::fs::symlink_metadata(path).map_err(|_| Stays::Gone)?;
        if !plain(&meta) {
            return Err(Stays::NotAPlainFile);
        }
        let since = self.began - CLOCK_SLACK;
        if meta.modified().is_ok_and(|t| t < since) || meta.created().is_ok_and(|t| t < since) {
            return Err(Stays::WasThere);
        }
        Ok(())
    }

    /// Reads the picture at `path` once it is whole on the disk: `None` while it is not yet.
    pub fn read(&self, path: &Path) -> Option<Taken> {
        let before = std::fs::symlink_metadata(path).ok().filter(|m| m.len() > 0 && m.len() <= MOST_BYTES)?;
        let sha256 = orbiters_core::visited::sha256_file(path).ok()?;
        // A picture still being written does not decode.
        let picture = image::open(path).ok()?.into_rgba8();
        let (links, code) = codes_in(&picture);
        let after = std::fs::symlink_metadata(path).ok()?;
        (after.len() == before.len() && after.modified().ok() == before.modified().ok())
            .then(|| Taken { path: path.to_path_buf(), size: before.len(), modified: before.modified().ok(), sha256, links, code })
    }
}

/// The web links of a picture's QR codes, and whether it has a code at all.
fn codes_in(picture: &image::RgbaImage) -> (Vec<String>, bool) {
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let frame = orbiters_qr::Pixels { width, height, stride: width * 4, data: picture.as_raw(), bgra: false };
    let mut looks = orbiters_qr::Looks::every();
    // Whole, nearer where one was glimpsed, then the middle: a poster across the room is small in a picture.
    for _ in 0..3 {
        let codes = looks.read(&looks.copy(&frame)).codes;
        if !codes.is_empty() {
            let mut links: Vec<String> = Vec::new();
            for link in codes.iter().filter_map(|c| orbiters_n4n0_core::qr::web_link(c).ok()) {
                if !links.contains(&link) {
                    links.push(link);
                }
            }
            return (links, true);
        }
    }
    (Vec::new(), false)
}

impl Taken {
    /// Whether this picture may go, now: a link was read in it, it is still a new picture of VRChat's in its own folder, and it is the very file
    /// that was read.
    pub fn may_go(&self, scan: &Scan) -> Result<(), Stays> {
        if self.links.is_empty() {
            return Err(Stays::NoLink);
        }
        scan.is_new(&self.path)?;
        let meta = std::fs::symlink_metadata(&self.path).map_err(|_| Stays::Gone)?;
        if meta.len() != self.size || meta.modified().ok() != self.modified {
            return Err(Stays::Changed);
        }
        match orbiters_core::visited::sha256_file(&self.path) {
            Ok(sha256) if sha256 == self.sha256 => Ok(()),
            Ok(_) => Err(Stays::Changed),
            Err(_) => Err(Stays::Gone),
        }
    }

    /// To the bin with it when it may: whether it went.
    pub fn go(&self, scan: &Scan, bin: impl FnOnce(&Path) -> anyhow::Result<()>) -> bool {
        match self.may_go(scan) {
            Ok(()) => match bin(&self.path) {
                Ok(()) => true,
                Err(e) => {
                    orbiters_core::log_warn!("a scanned picture stays: the Recycle Bin did not take it: {e}", e = e); // i18n: not shown (a log's line)
                    false
                }
            },
            Err(why) => {
                orbiters_core::log_info!("a scanned picture stays: {why}", why = format!("{why:?}")); // i18n: not shown (a log's line)
                false
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
