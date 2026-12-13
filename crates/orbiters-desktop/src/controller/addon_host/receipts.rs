//! The app's own record of the pictures it took for the add-on and the VRChats it started for it: written as each begins, by
//! the app, and the only evidence there is. What has no record here is the person's: a picture from before there were any,
//! one whose record could not be kept or read, one moved elsewhere, one of another member's.
//!
//! What a run of the app recorded, it holds in its own memory ([`Receipts::of`], [`Receipts::started`]); the file beside the
//! settings is a cache of it for the next run, and what comes from it is checked again against the disk at every use
//! ([`Picture::here`]): the very folder, by its identity on its disk, with the app's own marker in it.

use orbiters_projects::owned::{id_of, is_same, FileId};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// Kept at most: months of them.
const PICTURES: usize = 5000;
const STARTS: usize = 64;
const WORLDS: usize = 5000;
/// The marker in a picture's folder: its recording's own number.
const MARKER: &str = "addon.json";

/// A picture: the folder it was made in, and what tells that folder from one put at its path since.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Picture {
    /// Its recording's own number, and which segment of it.
    pub recording: String,
    pub member: String,
    pub root: PathBuf,
    pub name: String,
    /// Its folder on its disk.
    pub folder: FileId,
    /// The world the app saw it taken in.
    pub world: Option<(String, String)>,
    /// When it began (Unix seconds).
    pub at: u64,
}

/// What the marker says: the recording, and the folder it is of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Marker {
    recording: String,
    folder: FileId,
}

impl Picture {
    pub fn dir(&self) -> PathBuf {
        self.root.join(&self.name)
    }

    /// Its folder, while it is still that very one: a plain folder of the captures folder it was made in, never a link, with
    /// its own marker in it.
    pub fn here(&self) -> Option<PathBuf> {
        let dir = self.dir();
        let plain = std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) && is_same(&dir, self.folder) && dir.parent() == Some(self.root.as_path());
        let marker = std::fs::symlink_metadata(dir.join(MARKER)).ok().filter(|m| m.is_file() && m.len() < 4096).and_then(|_| std::fs::read(dir.join(MARKER)).ok());
        let marker: Option<Marker> = marker.and_then(|b| serde_json::from_slice(&b).ok());
        (plain && marker == Some(Marker { recording: self.recording.clone(), folder: self.folder })).then_some(dir)
    }
}

/// A VRChat started for the add-on beside the others, once it was found: that very process and its own log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Started {
    pub member: String,
    /// The run of the app and the identity's epoch in it.
    pub run: String,
    pub epoch: u64,
    pub profile: u32,
    pub pid: u32,
    /// When that process started (Unix seconds).
    pub born: u64,
    pub log: PathBuf,
    pub log_id: FileId,
    /// The link it was started into (`None`: home).
    pub link: Option<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Kept {
    pictures: VecDeque<Picture>,
    #[serde(default)]
    starts: VecDeque<Started>,
    /// Worlds one of the add-on's games was seen in, by member.
    #[serde(default)]
    worlds: VecDeque<(String, String)>,
}

pub(super) struct Receipts {
    kept: Kept,
    file: Option<PathBuf>,
    /// The file is there and could not be read: nothing is the add-on's, and nothing of it is written over.
    broken: bool,
    /// This run of the app.
    pub(super) run: String,
}

impl Receipts {
    pub(super) fn at(file: Option<PathBuf>) -> Self {
        let (kept, broken) = match file.as_ref().map(std::fs::read) {
            None => (Kept::default(), false),
            Some(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => (Kept::default(), false),
            Some(Err(_)) => (Kept::default(), true),
            Some(Ok(bytes)) => serde_json::from_slice(&bytes).map_or((Kept::default(), true), |k| (k, false)),
        };
        Self { kept, file, broken, run: uuid::Uuid::new_v4().simple().to_string() }
    }

    /// Keeps `next` in place of what there was, or leaves everything as it was.
    fn keep(&mut self, next: Kept) -> bool {
        if self.broken {
            return false;
        }
        if let Some(file) = &self.file {
            let written = serde_json::to_vec(&next).map_err(|e| e.to_string()).and_then(|b| orbiters_core::write_atomic(file, &b).map_err(|e| e.to_string()));
            if let Err(e) = written {
                log_warn!("the add-on's own record could not be kept: {e}", e = e); // i18n: not shown (diagnostics)
                return false;
            }
        }
        self.kept = next;
        true
    }

    /// Whether a record can be kept now (what is taken without one would be nobody's).
    pub(super) fn keeps(&mut self) -> bool {
        let same = self.kept.clone();
        self.keep(same)
    }

    /// The app's `recording` for `member` began in the folder `dir`: bound to that very folder, marked, or not at all.
    pub(super) fn picture(&mut self, recording: &str, member: &str, dir: &Path, world: Option<(String, String)>) -> bool {
        let (Some(root), Some(name)) = (dir.parent(), dir.file_name().and_then(|n| n.to_str())) else { return false };
        let plain = std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && !orbiters_projects::owned::is_link(&m));
        let Some(folder) = id_of(dir).ok().filter(|_| plain) else { return false };
        let marker = Marker { recording: recording.into(), folder };
        let marked = serde_json::to_vec(&marker).ok().and_then(|b| {
            // A new file: never one put there before.
            let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(dir.join(MARKER)).ok()?;
            std::io::Write::write_all(&mut file, &b).ok()?;
            file.sync_all().ok()
        });
        if marked.is_none() {
            return false;
        }
        let new = Picture { recording: recording.into(), member: member.into(), root: root.into(), name: name.into(), folder, world, at: orbiters_core::visited::now() };
        let mut next = self.kept.clone();
        next.pictures.retain(|p| !(p.root == new.root && p.name == new.name));
        next.pictures.push_back(new);
        while next.pictures.len() > PICTURES {
            next.pictures.pop_front();
        }
        self.keep(next)
    }

    /// The folder of a picture of `member`'s is gone for good.
    pub(super) fn gone(&mut self, dir: &Path) {
        let mut next = self.kept.clone();
        next.pictures.retain(|p| p.dir() != dir);
        self.keep(next);
    }

    /// The picture in `dir` is not the add-on's after all: its record and its marker go, and whatever of it could not be
    /// written, this run goes by it no more.
    pub(super) fn disown(&mut self, dir: &Path) {
        let _ = std::fs::remove_file(dir.join(MARKER));
        let mut next = self.kept.clone();
        next.pictures.retain(|p| p.dir() != dir);
        let kept = next.clone();
        if !self.keep(next) {
            self.kept = kept;
        }
    }

    pub(super) fn of(&self, member: &str) -> Vec<Picture> {
        self.kept.pictures.iter().filter(|p| p.member == member).cloned().collect()
    }

    /// A VRChat of the add-on's was found to be that process: the one there is of its profile's, whoever's the last was.
    pub(super) fn start(&mut self, started: Started) -> bool {
        let mut next = self.kept.clone();
        next.starts.retain(|s| s.profile != started.profile);
        next.starts.push_back(started);
        while next.starts.len() > STARTS {
            next.starts.pop_front();
        }
        self.keep(next)
    }

    /// A new start on that profile, or its VRChat is gone: nothing of an earlier one is resumed.
    pub(super) fn start_over(&mut self, profile: u32) {
        if self.kept.starts.iter().any(|s| s.profile == profile) {
            let mut next = self.kept.clone();
            next.starts.retain(|s| s.profile != profile);
            let kept = next.clone();
            if !self.keep(next) {
                // Whatever the file still says, this run goes by it no more.
                self.kept = kept;
            }
        }
    }

    /// The VRChat of `member`'s on that profile, as it was when it was found: in this run, under the identity there still is.
    pub(super) fn started(&self, member: &str, epoch: u64, profile: u32) -> Option<Started> {
        self.kept.starts.iter().find(|s| s.member == member && s.profile == profile && (s.run != self.run || s.epoch == epoch)).cloned()
    }

    /// One of the add-on's games was seen in `world`.
    pub(super) fn visited(&mut self, member: &str, world: &str) {
        let world = world.to_ascii_lowercase();
        if self.been(member, &world) {
            return;
        }
        let mut next = self.kept.clone();
        next.worlds.push_back((member.into(), world));
        while next.worlds.len() > WORLDS {
            next.worlds.pop_front();
        }
        self.keep(next);
    }

    /// Whether one of the add-on's games was in `world`, or a picture of its was taken there.
    pub(super) fn been(&self, member: &str, world: &str) -> bool {
        self.kept.worlds.iter().any(|(m, w)| m == member && w.eq_ignore_ascii_case(world))
            || self.kept.pictures.iter().any(|p| p.member == member && p.world.as_ref().is_some_and(|(w, _)| w.eq_ignore_ascii_case(world)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orbiters-receipts-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_picture_is_the_add_on_s_only_by_its_own_record_for_its_member_in_its_library() {
        let root = folder();
        let file = root.join("records.json");
        let one = root.join("one");
        std::fs::create_dir_all(&one).unwrap();
        let mut r = Receipts::at(Some(file.clone()));
        assert!(r.of("a").is_empty() && r.keeps());
        assert!(r.picture("r1", "a", &one, Some(("wrld_X".into(), "X".into()))));
        let r = Receipts::at(Some(file.clone()));
        assert_eq!((r.of("a").len(), r.of("b").len()), (1, 0), "kept, for that member");
        let picture = r.of("a")[0].clone();
        assert_eq!(picture.here(), Some(one.clone()));
        assert!(r.been("a", "WRLD_x") && !r.been("b", "wrld_X"));
        // verify2-r24 B2: another folder put at its path since is not it, whatever its dates, nor with its marker copied.
        let marker = std::fs::read(one.join(MARKER)).unwrap();
        std::fs::rename(&one, root.join("moved")).unwrap();
        assert_eq!(picture.here(), None, "gone");
        std::fs::create_dir_all(&one).unwrap();
        assert_eq!(picture.here(), None, "another folder at its path");
        std::fs::write(one.join(MARKER), &marker).unwrap();
        assert_eq!(picture.here(), None, "another folder, with the marker of the first");
        // The very folder, its marker gone or another's.
        std::fs::remove_dir_all(&one).unwrap();
        std::fs::rename(root.join("moved"), &one).unwrap();
        assert_eq!(picture.here(), Some(one.clone()), "itself again");
        std::fs::write(one.join(MARKER), b"{}").unwrap();
        assert_eq!(picture.here(), None);
        // A folder that has a marker already is not a recording that begins.
        let mut r = Receipts::at(None);
        assert!(!r.picture("r2", "a", &one, None) && r.of("a").is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_record_that_cannot_be_read_or_kept_makes_nothing_the_add_on_s() {
        let root = folder();
        let file = root.join("records.json");
        for (i, bad) in [&b"{ not json"[..], b"[]", b"", b"{}"].into_iter().enumerate() {
            let one = root.join(format!("one{i}"));
            std::fs::create_dir_all(&one).unwrap();
            std::fs::write(&file, bad).unwrap();
            let mut r = Receipts::at(Some(file.clone()));
            assert!(!r.keeps() && !r.picture("r", "a", &one, None) && r.of("a").is_empty(), "{bad:?}");
            assert_eq!(std::fs::read(&file).unwrap(), bad, "what could not be read is not written over");
        }
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir_all(&file).unwrap();
        let one = root.join("last");
        std::fs::create_dir_all(&one).unwrap();
        let mut r = Receipts::at(Some(file.clone()));
        assert!(!r.keeps() && !r.picture("r", "a", &one, None) && r.of("a").is_empty(), "a folder where the file would be");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// verify2-r24 B6: a start is remembered as the very process it became, for one member; another member's start on the
    /// profile, or a later identity of this run, ends it.
    #[test]
    fn a_start_is_remembered_as_the_process_it_became_for_one_member() {
        let root = folder();
        let file = root.join("records.json");
        let mut r = Receipts::at(Some(file.clone()));
        let one = |r: &Receipts, member: &str, epoch, pid| Started { member: member.into(), run: r.run.clone(), epoch, profile: 1, pid, born: 10, log: root.join("l"), log_id: FileId { volume: 1, index: 2, born: 0 }, link: None };
        assert!(r.start(one(&r, "a", 3, 41)));
        assert_eq!(r.started("a", 3, 1).unwrap().pid, 41);
        assert!(r.started("a", 4, 1).is_none() && r.started("b", 3, 1).is_none() && r.started("a", 3, 2).is_none());
        let next = Receipts::at(Some(file.clone()));
        assert_eq!(next.started("a", 1, 1).unwrap().pid, 41, "the next run of the app: epochs are counted anew, the member is who it was");
        assert!(next.started("b", 1, 1).is_none());
        assert!(r.start(one(&r, "b", 5, 42)));
        assert!(r.started("a", 3, 1).is_none(), "another member's start on it");
        r.start_over(1);
        assert!(r.started("b", 5, 1).is_none() && Receipts::at(Some(file)).started("b", 1, 1).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }
}
