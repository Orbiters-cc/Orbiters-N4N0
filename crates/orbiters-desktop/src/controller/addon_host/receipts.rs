//! The app's own record of the pictures it took for the add-on and the VRChats it started for it: written as each begins, by
//! the app, and the only evidence there is. What has no record here is the person's: a picture from before there were any,
//! one whose record could not be kept or read, one moved elsewhere, one of another member's.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// Kept at most: months of them.
const PICTURES: usize = 5000;
const STARTS: usize = 64;
const WORLDS: usize = 5000;

/// A picture: where it was made, and what tells its folder from one put at its path since.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Picture {
    pub member: String,
    pub root: PathBuf,
    pub name: String,
    /// When its folder was made, in the file system's own precision (nanoseconds since 1970).
    pub made: Option<u128>,
    /// The world the app saw it taken in.
    pub world: Option<(String, String)>,
}

impl Picture {
    pub fn dir(&self) -> PathBuf {
        self.root.join(&self.name)
    }

    /// Its folder, while it is still that very one: a plain folder of the captures folder it was made in, never a link.
    pub fn here(&self) -> Option<PathBuf> {
        let dir = self.dir();
        let meta = std::fs::symlink_metadata(&dir).ok()?;
        let same = self.made.is_none() || made(&meta) == self.made;
        (meta.is_dir() && !meta.file_type().is_symlink() && dir.parent() == Some(self.root.as_path()) && same).then_some(dir)
    }
}

fn made(meta: &std::fs::Metadata) -> Option<u128> {
    meta.created().ok()?.duration_since(std::time::SystemTime::UNIX_EPOCH).ok().map(|d| d.as_nanos())
}

/// A VRChat started for the add-on beside the others.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Started {
    pub member: String,
    pub profile: u32,
    /// Unix seconds.
    pub at: u64,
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
}

impl Receipts {
    pub(super) fn at(file: Option<PathBuf>) -> Self {
        let (kept, broken) = match file.as_ref().map(std::fs::read) {
            None => (Kept::default(), false),
            Some(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => (Kept::default(), false),
            Some(Err(_)) => (Kept::default(), true),
            Some(Ok(bytes)) => serde_json::from_slice(&bytes).map_or((Kept::default(), true), |k| (k, false)),
        };
        Self { kept, file, broken }
    }

    /// Keeps `next` in place of what there was, or leaves everything as it was.
    fn keep(&mut self, next: Kept) -> bool {
        if self.broken {
            return false;
        }
        if let Some(file) = &self.file {
            let written = serde_json::to_vec(&next).map_err(|e| e.to_string()).and_then(|b| orbiters_core::write_atomic(file, &b).map_err(|e| e.to_string()));
            if let Err(e) = written {
                eprintln!("the add-on's own record could not be kept: {e}"); // i18n: not shown (diagnostics)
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

    /// The app began a picture for `member` in `dir`.
    pub(super) fn picture(&mut self, member: &str, dir: &Path, world: Option<(String, String)>) -> bool {
        let (Some(root), Some(name)) = (dir.parent(), dir.file_name().and_then(|n| n.to_str())) else { return false };
        let made = std::fs::symlink_metadata(dir).ok().and_then(|m| made(&m));
        let new = Picture { member: member.into(), root: root.into(), name: name.into(), made, world };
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

    pub(super) fn of(&self, member: &str) -> Vec<Picture> {
        self.kept.pictures.iter().filter(|p| p.member == member).cloned().collect()
    }

    pub(super) fn start(&mut self, member: &str, profile: u32, at: u64) -> bool {
        let mut next = self.kept.clone();
        next.starts.retain(|s| !(s.member == member && s.profile == profile));
        next.starts.push_back(Started { member: member.into(), profile, at });
        while next.starts.len() > STARTS {
            next.starts.pop_front();
        }
        self.keep(next)
    }

    pub(super) fn started(&self, member: &str, profile: u32) -> Option<Started> {
        self.kept.starts.iter().rev().find(|s| s.member == member && s.profile == profile).cloned()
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
        let file = root.join("receipts.json");
        let one = root.join("one");
        std::fs::create_dir_all(&one).unwrap();
        let mut r = Receipts::at(Some(file.clone()));
        assert!(r.of("a").is_empty() && r.keeps());
        assert!(r.picture("a", &one, Some(("wrld_X".into(), "X".into()))));
        let r = Receipts::at(Some(file.clone()));
        assert_eq!((r.of("a").len(), r.of("b").len()), (1, 0), "kept, for that member");
        assert_eq!(r.of("a")[0].here(), Some(one.clone()));
        assert!(r.been("a", "WRLD_x") && !r.been("b", "wrld_X"));
        // Another folder put at its path since is not it.
        std::fs::remove_dir(&one).unwrap();
        assert_eq!(r.of("a")[0].here(), None, "gone");
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::create_dir_all(&one).unwrap();
        let again = std::fs::symlink_metadata(&one).ok().and_then(|m| made(&m));
        // (Windows may hand a folder made again within seconds its old date: then nothing tells them apart.)
        if again != r.of("a")[0].made {
            assert_eq!(r.of("a")[0].here(), None, "another folder at its path");
        }
        let other = Picture { made: Some(1), ..r.of("a")[0].clone() };
        assert_eq!(other.here(), None, "made at another time");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_record_that_cannot_be_read_or_kept_makes_nothing_the_add_on_s() {
        let root = folder();
        let one = root.join("one");
        std::fs::create_dir_all(&one).unwrap();
        let file = root.join("receipts.json");
        for bad in [&b"{ not json"[..], b"[]", b"", b"{}"] {
            std::fs::write(&file, bad).unwrap();
            let mut r = Receipts::at(Some(file.clone()));
            assert!(!r.keeps() && !r.picture("a", &one, None) && r.of("a").is_empty(), "{bad:?}");
            assert_eq!(std::fs::read(&file).unwrap(), bad, "what could not be read is not written over");
        }
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir_all(&file).unwrap();
        let mut r = Receipts::at(Some(file.clone()));
        assert!(!r.keeps() && !r.picture("a", &one, None) && r.of("a").is_empty(), "a folder where the file would be");
        let _ = std::fs::remove_dir_all(&root);
    }
}
