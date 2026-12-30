//! Account-scoped direct project exchange. Only the host knows application paths.
#[cfg(test)]
use orbiters_test_disk as _;

use orbiters_pictures::{
    capture::{valid_rel, FileRef},
    fsx, Id,
};
use orbiters_projects::{discovery, owned, size, templates};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
#[cfg(test)]
mod picture_tests;
#[cfg(test)]
mod review;
mod scan;
#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    pub device: String,
    pub id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Get(Key),
    Stop(Key),
    Follow(Key, bool),
    KeepBoth(Key),
    UseLocal(Key),
    UseRemote(Key),
    BringBack(Key),
    TakeCurrent(Key),
    PublishRestored(Key),
    Approve(Key, Id),
    Rescue(Key),
    Reconnect(Key, PathBuf),
    Dismiss(Key),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reason {
    Missing,
    UnityOpen,
    Changed,
    Name,
    Collision,
    Link,
    Package,
    Restore,
    Registration,
    SizeUnknown,
    SpaceUnknown,
    NoSpace,
    TooLarge,
    Invalid,
    Disk,
    Offline,
    Paused,
    Recovery,
    BackupFull,
    Update,
    PackageConflict,
    Busy,
    SavedBeside,
    UnsupportedVolume,
}
impl Reason {
    /// A fault of this app's, which its log reports; every other reason is a state of the project, of a computer or of the link, and its
    /// row in the window says it to the person who can change it.
    fn ours(self) -> bool {
        match self {
            // What the app itself makes and keeps: the copy's packages put back, its place in the gallery, its own journal and book, and a
            // recovery that had to leave files beside the project.
            Self::Restore | Self::Registration | Self::Recovery | Self::SavedBeside => true,
            // A file's read or write refused, for a reason no other name here covers: the copy waits, its row says so, and the log has Windows'
            // own number for it ([`refused`]).
            Self::Disk => false,
            // The project as it is: its folders, names, links and package files (`Package`: one missing, unreadable or of another place),
            // or not of a Unity project's shape (`Invalid`).
            Self::Package | Self::Invalid | Self::Name | Self::Collision | Self::Link | Self::TooLarge | Self::PackageConflict | Self::Changed => false,
            // The computer or the other one: no room, a disk of another kind, a file in use, away, another version of the app.
            Self::NoSpace | Self::SpaceUnknown | Self::SizeUnknown | Self::UnsupportedVolume | Self::BackupFull | Self::Busy | Self::Update | Self::Missing | Self::UnityOpen | Self::Paused | Self::Offline => false,
        }
    }
}
type Result<T> = std::result::Result<T, Reason>;

thread_local! {
    static REFUSED: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

/// The system's number of the last [`Reason::Disk`] of this thread since it was last asked for, for the log (0: none known).
fn refused() -> i32 {
    REFUSED.take()
}

impl From<std::io::Error> for Reason {
    fn from(e: std::io::Error) -> Self {
        if cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33)) {
            return Self::Busy;
        }
        if e.kind() == std::io::ErrorKind::StorageFull {
            Self::NoSpace
        } else {
            REFUSED.set(e.raw_os_error().unwrap_or(0));
            Self::Disk
        }
    }
}
impl From<postcard::Error> for Reason {
    fn from(_: postcard::Error) -> Self {
        Self::Invalid
    }
}
impl std::fmt::Display for Reason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl orbiters_core::app_log::Plain for Reason {
    fn plain(&self) -> String {
        self.to_string()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Available,
    Waiting,
    Copying {
        bytes: u64,
        total: u64,
    },
    Restoring,
    BringingBack {
        bytes: u64,
        total: u64,
    },
    Following,
    Stopped,
    Conflict,
    RestoreChoice,
    Confirm {
        revision: Id,
        removed: u32,
        replaced: u32,
        files: u32,
        #[serde(default)]
        assets: Counts,
        #[serde(default)]
        settings: Counts,
        #[serde(default)]
        packages: Counts,
    },
    Error(Reason),
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub removed: u32,
    pub replaced: u32,
    pub files: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub key: Key,
    pub name: String,
    pub unity: String,
    pub kind: discovery::Kind,
    pub hidden: bool,
    pub modified: u64,
    pub bytes: Option<u64>,
    pub cover_jpeg: String,
    pub online: bool,
    pub excluded: Exclusions,
    pub following: bool,
    pub state: State,
    pub destination: Option<PathBuf>,
    pub matching: Vec<PathBuf>,
    pub paused_by: Vec<String>,
    pub requested: bool,
    pub waiting_for: Option<String>,
    pub restore_on: Option<String>,
    pub choice_ended: Option<String>,
    pub question_revision: Option<Id>,
    pub error_device: Option<String>,
    pub files: u32,
    pub required_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    pub conflict: Option<PathBuf>,
    pub conflict_reason: Option<Reason>,
    pub can_bring_back: bool,
    pub recovered: Option<PathBuf>,
    pub retained_files_only: bool,
    pub recovery_error: Option<Reason>,
    /// A relative file or package identifier for the person, never for a log.
    pub item: Option<String>,
}
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub projects: Vec<Project>,
    pub error: Option<Reason>,
    pub gallery_generation: u64,
    /// Project id to device ids known to hold a copy, including this device.
    pub holders: BTreeMap<String, Vec<String>>,
    pub local: BTreeMap<String, PathBuf>,
    pub keepers: BTreeMap<String, String>,
}

pub struct Local {
    pub path: PathBuf,
    pub hidden: bool,
    pub cover_jpeg: String,
    /// What that small picture was made from.
    pub picture: Option<pictures::Source>,
}
pub type Check = Arc<dyn Fn() -> bool + Send + Sync>;
pub struct Host {
    pub data: PathBuf,
    pub destination: PathBuf,
    pub key: [u8; 32],
    pub age_retired: Arc<dyn Fn(Duration) + Send + Sync>,
    pub keeps: Arc<dyn Fn(&Path, bool) -> bool + Send + Sync>,
    pub list: Arc<dyn Fn() -> Vec<Local> + Send + Sync>,
    pub register: Arc<dyn Fn(&Path) -> bool + Send + Sync>,
    pub restore: Arc<dyn Fn(&Path, owned::FileId) -> bool + Send + Sync>,
    pub room: Arc<dyn Fn(&Path) -> Option<size::Room> + Send + Sync>,
    pub current: Check,
    pub playing: Check,
    pub wake: Arc<dyn Fn() + Send + Sync>,
    /// Where the other computers' sharp pictures are kept, and what is told when one came.
    pub pictures: PathBuf,
    pub picture_came: Arc<dyn Fn() + Send + Sync>,
    /// The link sends something else than these.
    pub busy: Check,
}
const MAX_FILES: usize = 500_000;
const MAX_BYTES: u64 = 1 << 40;
const PAGE: usize = 256;
const CHUNK: u64 = 768 * 1024;
type Stop<'a> = &'a (dyn Fn() -> bool + Sync);
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    file: FileRef,
    dir: bool,
    exec: bool,
    readonly: bool,
}
fn digest(entries: &[Entry]) -> Id {
    digest_entries(entries.iter())
}
fn digest_entries<'a>(entries: impl Iterator<Item = &'a Entry>) -> Id {
    let mut h = blake3::Hasher::new_derive_key("Orbiters project revision v1");
    for e in entries {
        h.update(&postcard::to_stdvec(e).expect("entry"));
    }
    *h.finalize().as_bytes()
}

mod journal;
mod local;
pub mod pictures;
mod store;
mod transfer;
mod watch;
mod wire;
mod worker;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use orbiters_core::locks::*;
use orbiters_link::{wire::PROJECTS, Background, DeviceId, Handlers, PeerPath, Reply};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::sync::{Mutex, Weak};
use std::time::{Duration, Instant};
use store::*;
pub use worker::Exchange;
fn peer(id: DeviceId) -> String {
    URL_SAFE_NO_PAD.encode(id.as_bytes())
}
fn fresh() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

pub use scan::{stamp as file_stamp, Stamp as FileStamp};
#[cfg(not(test))]
pub use store::{age_retired, recover_at_start, retire};

pub use templates::Exclusions;

#[cfg(test)]
mod reported {
    use super::Reason;

    /// "project copy paused (Package)", "(Invalid)" and "(Disk)" were reports of projects and disks as their people keep them; what this
    /// app failed to put back still is one.
    #[test]
    fn a_project_s_own_state_is_no_report() {
        let room = Reason::from(std::io::Error::from(std::io::ErrorKind::StorageFull));
        let refused = Reason::from(std::io::Error::from_raw_os_error(5));
        assert_eq!((refused, super::refused(), super::refused()), (Reason::Disk, 5, 0), "the log can say what the disk said");
        assert!([Reason::Package, Reason::Invalid, Reason::Offline, room, refused].iter().all(|r| !r.ours()));
        assert!([Reason::Restore, Reason::Registration, Reason::Recovery, Reason::SavedBeside].iter().all(|r| r.ours()));
    }
}
