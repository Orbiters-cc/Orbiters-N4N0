//! A temporary extension of the local reconstruction queue over an authenticated
//! direct link. No mailbox messages, path arguments or general-purpose blob reads.
#[cfg(test)]
use orbiters_test_disk as _;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use orbiters_core::{locks::*, reconstruction as rec};
use orbiters_link::{wire::RECONSTRUCT, Background, DeviceId, Handlers, PeerPath, Reply};
use orbiters_pictures::{
    capture::{FileRef, Manifest},
    fsx, Id,
};
use orbiters_projects::owned;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, Weak,
    },
    thread,
    time::{Duration, Instant},
};
mod files;
mod jobs;
mod service;
pub use files::FrameIndex;
use files::*;
use jobs::*;
pub use service::Exchange;
use service::*;
#[cfg(test)]
mod tests;

pub type Result<T> = std::result::Result<T, Reason>;
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Reason {
    Offline,
    Update,
    Off,
    Busy,
    Playing,
    Battery,
    SpaceUnknown,
    NoSpace,
    Disk,
    Invalid,
    Changed,
    Stopped,
    Worker,
    /// The same on the computer that says it, not on the one it speaks with.
    NoSpaceHere,
    DiskHere,
    /// This capture cannot go to another computer: its frames are damaged or beyond the limits.
    Unusable,
}
/// A file is always this computer's.
impl From<std::io::Error> for Reason {
    fn from(e: std::io::Error) -> Self {
        if e.kind() == std::io::ErrorKind::StorageFull {
            Self::NoSpaceHere
        } else {
            Self::DiskHere
        }
    }
}
impl Reason {
    /// As this computer says what another one told it: "here" is over there.
    fn told(self) -> Self {
        match self {
            Self::NoSpaceHere => Self::NoSpace,
            Self::DiskHere => Self::Disk,
            other => other,
        }
    }
}
impl From<postcard::Error> for Reason {
    fn from(_: postcard::Error) -> Self {
        Self::Invalid
    }
}
fn check(ok: bool) -> Result<()> {
    ok.then_some(()).ok_or(Reason::Invalid)
}
fn peer(id: DeviceId) -> String {
    URL_SAFE_NO_PAD.encode(id.as_bytes())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Class {
    Integrated,
    #[default]
    Standard,
    Fast,
    HighEnd,
}
impl Class {
    pub fn from_adapter(name: &str) -> Self {
        let n = name.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
        if has(&["5090", "5080", "4090", "4080", "7900 xt", "ultra"]) {
            Self::HighEnd
        } else if has(&["rtx", "radeon rx", " max", " pro"]) {
            Self::Fast
        } else if has(&["intel", "integrated", "uhd"]) {
            Self::Integrated
        } else {
            Self::Standard
        }
    }
    fn seconds(self) -> u32 {
        match self {
            Self::HighEnd => 40,
            Self::Fast => 90,
            Self::Standard => 180,
            Self::Integrated => 360,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capacity {
    pub class: Class,
    /// Elapsed milliseconds per 1,000 training iterations. None before the first run.
    pub measured_ms: Option<u32>,
    pub queue: u32,
    pub playing: bool,
    pub allowed_playing: bool,
    pub battery: bool,
    pub off: bool,
    pub capturing: bool,
}
impl Capacity {
    pub fn refusal(&self) -> Option<Reason> {
        if self.off {
            Some(Reason::Off)
        } else if self.battery {
            Some(Reason::Battery)
        } else if self.playing && !self.allowed_playing {
            Some(Reason::Playing)
        } else if self.capturing || self.queue > 0 {
            Some(Reason::Busy)
        } else {
            None
        }
    }
    pub fn training_seconds(&self) -> u32 {
        self.measured_ms.map(|n| ((n as u64 * DEFAULT_STEPS as u64).div_ceil(1_000_000)).clamp(1, 86400) as u32).unwrap_or_else(|| self.class.seconds())
    }
    pub fn local_seconds(&self) -> u32 {
        self.training_seconds().saturating_mul(1 + self.queue.min(1000))
    }
}
pub fn measurement(report: &rec::Report) -> Option<u32> {
    (report.pacing.is_none() && report.iterations > 0 && report.seconds.is_finite() && report.seconds > 0.)
        .then(|| (report.seconds * 1_000_000. / report.iterations as f32).round().max(1.) as u32)
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Computer {
    pub device: String,
    pub capacity: Capacity,
    pub bytes_per_second: Option<u64>,
    pub refusal: Option<Reason>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Estimate {
    pub device: String,
    pub transfer_seconds: u32,
    pub seconds: u32,
    pub reused: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub dir: PathBuf,
    pub bytes: u64,
    /// None means immediately. Otherwise the estimate starts after this hold.
    #[serde(default)]
    pub here_after: Option<Reason>,
    /// Sender may have to wait for permission to move data even if the worker is idle.
    #[serde(default)]
    pub transfer_after: Option<Reason>,
    pub here_seconds: u32,
    pub choices: Vec<Estimate>,
    pub fastest: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Preparing,
    Sending,
    Queued,
    Running,
    Paused,
    Returning,
    Waiting(Reason),
    Local(Option<Reason>),
    Finished,
    Stopped,
    Failed(Reason),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub dir: PathBuf,
    pub device: String,
    pub incoming: bool,
    pub state: State,
    pub progress: u16,
    pub first: bool,
    pub sent: u64,
    pub received: u64,
    pub total: u64,
    pub wait: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub here: Capacity,
    pub computers: Vec<Computer>,
    /// The latest comparison of each capture, the newest last.
    pub offers: Vec<Offer>,
    pub jobs: Vec<Job>,
    /// What could not even begin, by capture, until it is asked for again.
    pub refusals: Vec<Refusal>,
    /// What belongs to no capture: a kept request that cannot be read.
    pub error: Option<Reason>,
}
/// Why a command about one capture was not taken. A job that began says so in its own row instead.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub dir: PathBuf,
    pub reason: Reason,
    /// Its 3D view was asked for. Otherwise only the comparison was.
    pub make: bool,
}
/// Comparisons and refusals kept: a long evening of captures, not a whole library.
const KEPT: usize = 32;
impl Snapshot {
    pub fn offer(&self, dir: &Path) -> Option<&Offer> {
        self.offers.iter().find(|o| o.dir == dir)
    }
    pub fn refusal(&self, dir: &Path) -> Option<&Refusal> {
        self.refusals.iter().find(|r| r.dir == dir)
    }
    pub(crate) fn compared(&mut self, offer: Offer) {
        self.refusals.retain(|r| r.make || r.dir != offer.dir);
        self.offers.retain(|o| o.dir != offer.dir);
        self.offers.push(offer);
        let over = self.offers.len().saturating_sub(KEPT);
        self.offers.drain(..over);
    }
    pub(crate) fn refused(&mut self, dir: &Path, reason: Reason, make: bool) {
        // The old comparison was of what is no longer so.
        self.offers.retain(|o| o.dir != dir);
        if !make && self.refusal(dir).is_some_and(|r| r.make) {
            return;
        }
        self.refusals.retain(|r| r.dir != dir);
        self.refusals.push(Refusal { dir: dir.into(), reason, make });
        let over = self.refusals.len().saturating_sub(KEPT);
        self.refusals.drain(..over);
    }
    pub(crate) fn asked_again(&mut self, dir: &Path) {
        self.refusals.retain(|r| r.dir != dir)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Automatic,
    Device(String),
    Here,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Estimate(PathBuf),
    Make {
        dir: PathBuf,
        target: Target,
        wait: bool,
    },
    Stop(PathBuf),
    Dismiss(PathBuf),
    /// An automatic start without a press. Wait for play to finish.
    MakeBackground {
        dir: PathBuf,
        target: Target,
        wait: bool,
    },
}

/// The host always owns queue admission, pause policy and local library events.
pub trait Queue: Send + Sync {
    fn capacity(&self) -> Capacity;
    /// Hot path on the asking computer. Independent of permission to help.
    fn activity(&self) -> (bool, bool) {
        let c = self.capacity();
        (c.playing, c.capturing)
    }
    fn transfer_held(&self) -> bool {
        let c = self.capacity();
        c.capturing || (c.playing && !c.allowed_playing)
    }
    fn local_hold(&self, _dir: &Path) -> Option<Reason> {
        let c = self.capacity();
        if c.playing && !c.allowed_playing {
            Some(Reason::Playing)
        } else if c.capturing || c.queue > 0 {
            Some(Reason::Busy)
        } else {
            None
        }
    }
    /// The account was retired permanently. Normal shutdown keeps the journal.
    fn retiring(&self) -> bool {
        true
    }
    fn pause(&self, _dir: &Path) -> Result<()> {
        Ok(())
    }
    fn checkpoint(&self, dir: &Path) {
        let _ = self.pause(dir);
    }
    fn keep_awake(&self) -> Box<dyn Send> {
        Box::new(())
    }
    fn display_name(&self, _device: &str) -> Option<String> {
        None
    }
    fn available(&self, dir: &Path) -> bool;
    fn here(&self, dir: &Path) -> Result<()>;
    fn enqueue(&self, dir: &Path, from: &str) -> Result<()>;
    fn progress(&self, dir: &Path) -> Result<Progress>;
    fn cancel(&self, dir: &Path);
    fn publish(&self, dir: &Path, first: bool, install: &mut dyn FnMut() -> Result<()>) -> Result<()>;
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub queued: bool,
    pub paused: bool,
    pub permille: u16,
    pub first: bool,
    pub finished: bool,
}
pub type FindCopy = Arc<dyn Fn(&Id, &dyn Fn() -> bool) -> Option<PathBuf> + Send + Sync>;
pub struct Host {
    pub data: PathBuf,
    pub key: Id,
    pub version: String,
    pub queue: Arc<dyn Queue>,
    pub current: Arc<dyn Fn() -> bool + Send + Sync>,
    pub wake: Arc<dyn Fn() + Send + Sync>,
    pub free: Arc<dyn Fn(&Path) -> Option<u64> + Send + Sync>,
    /// Find a local media copy by the hash of its frames.bin.
    pub copy: FindCopy,
}
