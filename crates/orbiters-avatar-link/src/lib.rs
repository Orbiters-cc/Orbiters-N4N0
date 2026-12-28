//! The avatar worn, from the computer that has its Unity project to the one whose Home shows it: over the direct link of the person's own
//! computers, in ranges, the parts it can be drawn with first. What is sent is `orbiters_character::packed`'s, never the project.
//!
//! This moves files and checks their hashes. It does not unpack: whoever shows the avatar does, says what came of it
//! ([`Exchange::checked`]), and keeps it. `docs/avatar-link-design.md`.
#[cfg(test)]
use orbiters_test_disk as _;

mod fetch;
mod serve;
#[cfg(test)]
mod tests;
mod wire;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use orbiters_core::locks::*;
use orbiters_link::{Background, DeviceId, FreeSpace, PeerPath};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
pub use wire::Version;

/// Home says again and again which avatar it wants, while it shows: this long after the last time nobody does.
pub const WANTED_FOR: Duration = Duration::from_secs(60);

type Says = Arc<dyn Fn() -> bool + Send + Sync>;

/// What this computer's own projects have of an avatar.
#[derive(Clone, Debug, Default)]
pub struct Found {
    /// Its project was chosen by hand.
    pub chosen: bool,
    /// When it was saved, in seconds since 1970.
    pub saved: u64,
    /// The last packed file of it, whatever became of the project since.
    pub packed: Option<PathBuf>,
    /// That file is of the project as it is now. Not looked at when `quiet`: then it is `false`.
    pub current: bool,
}

/// The packed avatars of this computer.
pub trait Shelf: Send + Sync {
    /// Whether a project here has it: the hand's choice first. Dates and sizes only; `quiet` (a game runs): not even those, only what
    /// is known already.
    fn find(&self, avatar: &str, quiet: bool) -> Option<Found>;
    /// Begins to pack it, if it is not being packed. `false`: it cannot be, as its files are now. Never asked while a game runs.
    fn make(&self, avatar: &str) -> bool;
    /// What was kept of one that came from another computer.
    fn kept(&self, avatar: &str) -> Option<PathBuf>;
}

pub struct Host {
    /// Where the parts on their way are written. Nothing else is in it: it is emptied at the start.
    pub coming: PathBuf,
    /// The same account, and sharing is on.
    pub current: Says,
    /// A game runs on this computer.
    pub playing: Says,
    /// Something else of the link is on its way to another computer.
    pub busy: Says,
    pub shelf: Arc<dyn Shelf>,
    /// The avatar worn now: packed before anybody asks.
    pub worn: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    /// The snapshot changed.
    pub wake: Arc<dyn Fn() + Send + Sync>,
    pub free: FreeSpace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage {
    /// Asked for, nothing here yet.
    Looking,
    /// No computer that can be reached has it.
    Nowhere,
    /// Nothing of it can be brought: [`Snapshot::why`].
    Not,
    Coming,
    /// It can be drawn, its pictures small.
    Small,
    /// All of it is in the folder.
    All,
    /// What is kept here is what is there.
    Kept,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Why {
    /// It is being read and packed there.
    Making,
    /// A game runs there and nothing of it is packed.
    Playing,
    UpdateThere,
    UpdateHere,
    /// Its project cannot be read there.
    Unreadable,
    /// What came is not what was said, or cannot be shown.
    Broken,
    /// It took too long, or the other computer went away meanwhile.
    Stopped,
    NoSpace,
    Disk,
}

/// How the avatar asked for is coming.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub avatar: String,
    /// The computer it comes from.
    pub device: Option<String>,
    pub stage: Stage,
    pub why: Option<Why>,
    pub version: Option<Version>,
    /// Its parts: [`list_file`] and [`part_file`].
    pub folder: Option<PathBuf>,
    pub done: u64,
    pub total: u64,
}

/// What the window with Home says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    /// [`Exchange::want`].
    Want(Option<String>),
    /// [`Exchange::checked`].
    Checked { version: Version, good: bool },
    /// [`Exchange::again`].
    Again,
}

pub fn list_file(folder: &Path, version: &Version) -> PathBuf {
    folder.join(format!("{}.list", blake3::Hash::from_bytes(*version).to_hex()))
}
pub fn part_file(folder: &Path, hash: &[u8; 32]) -> PathBuf {
    folder.join(blake3::Hash::from_bytes(*hash).to_hex().as_str())
}

/// A computer, as [`Snapshot::device`] names it.
pub fn peer(id: DeviceId) -> String {
    URL_SAFE_NO_PAD.encode(id.as_bytes())
}

#[derive(Default)]
struct Shared {
    service: Mutex<Option<Arc<Service>>>,
    /// The avatar Home wants, and when it last said so.
    want: Mutex<Option<(String, Instant)>>,
}

#[derive(Clone, Default)]
pub struct Exchange(Arc<Shared>);

struct Service {
    host: Host,
    bg: Weak<Background>,
    shared: Weak<Shared>,
    stop: AtomicBool,
    until: Mutex<Instant>,
    peers: Mutex<Vec<DeviceId>>,
    /// The files of versions this computer told of: a request for bytes names the version.
    told: Mutex<BTreeMap<Version, PathBuf>>,
    /// Asked for while a game ran: looked at after it.
    after: Mutex<BTreeSet<String>>,
    sending: AtomicUsize,
    /// When the next bytes may leave while a game runs.
    pace: Mutex<Instant>,
    view: Mutex<Option<Snapshot>>,
    /// Versions that turned out to be no good.
    refused: Mutex<BTreeSet<Version>>,
    /// Something was said that does not wait for the next look.
    now: AtomicBool,
    thread: Mutex<Option<thread::Thread>>,
    #[cfg(test)]
    line: tests::Line,
}

impl Exchange {
    /// Every so often, and whenever one of these changed: who the person's computers are, and until when that is known.
    pub fn turn(&self, bg: &Arc<Background>, peers: Vec<DeviceId>, until: Option<Instant>, host: impl FnOnce() -> Host) {
        let mut slot = self.0.service.locked();
        if let Some(s) = slot.as_ref() {
            *s.peers.locked() = peers;
            if let Some(t) = until {
                *s.until.locked() = t;
            }
            let s = s.clone();
            drop(slot);
            s.after_the_game();
            return s.wake();
        }
        let s = Arc::new(Service {
            host: host(),
            bg: Arc::downgrade(bg),
            shared: Arc::downgrade(&self.0),
            stop: AtomicBool::new(false),
            until: Mutex::new(until.unwrap_or_else(Instant::now)),
            peers: Mutex::new(peers),
            told: Mutex::default(),
            after: Mutex::default(),
            sending: AtomicUsize::new(0),
            pace: Mutex::new(Instant::now()),
            view: Mutex::default(),
            refused: Mutex::default(),
            now: AtomicBool::new(false),
            thread: Mutex::default(),
            #[cfg(test)]
            line: Default::default(),
        });
        *slot = Some(s.clone());
        let started = thread::Builder::new().name("device-avatar".into()).spawn(move || {
            *s.thread.locked() = Some(thread::current());
            s.run()
        });
        if started.is_err() {
            *slot = None;
        }
    }

    pub fn stop(&self) {
        if let Some(s) = self.0.service.locked().take() {
            s.stop.store(true, Ordering::Release);
            s.wake();
        }
    }

    /// A computer of the person's is there, or was.
    pub fn running(&self) -> bool {
        self.0.service.locked().is_some()
    }

    pub fn command(&self, command: Command) {
        match command {
            Command::Want(avatar) => self.want(avatar.as_deref()),
            Command::Checked { version, good } => self.checked(&version, good),
            Command::Again => self.again(),
        }
    }

    /// The avatar Home shows and no project of this computer has; none when it shows none, or not now. Forgotten after
    /// [`WANTED_FOR`]: a window that is gone wants nothing.
    pub fn want(&self, avatar: Option<&str>) {
        let avatar = avatar.filter(|a| orbiters_character::packed::is_avatar(a));
        let before = std::mem::replace(&mut *self.0.want.locked(), avatar.map(|a| (a.to_string(), Instant::now())));
        if before.as_ref().map(|b| b.0.as_str()) != avatar {
            if let Some(s) = self.service() {
                s.wake();
            }
        }
    }

    /// What came of a version once it was unpacked and looked at: `good` when it is kept now. One that is not is not asked for again.
    pub fn checked(&self, version: &Version, good: bool) {
        if let Some(s) = self.service() {
            s.checked(version, good);
        }
    }

    /// The person asks for it once more.
    pub fn again(&self) {
        if let Some(s) = self.service() {
            s.refused.locked().clear();
            s.show(|v| {
                if v.stage == Stage::Not {
                    (v.stage, v.why) = (Stage::Looking, None);
                }
            });
            s.now.store(true, Ordering::Release);
            s.wake();
        }
    }

    pub fn snapshot(&self) -> Option<Snapshot> {
        self.service()?.view.locked().clone()
    }

    fn service(&self) -> Option<Arc<Service>> {
        self.0.service.locked().clone()
    }
}

impl Shared {
    fn wanted(&self) -> Option<String> {
        self.want.locked().as_ref().filter(|w| w.1.elapsed() < WANTED_FOR).map(|w| w.0.clone())
    }
}

impl Service {
    fn active(&self) -> bool {
        !self.stop.load(Ordering::Acquire) && Instant::now() < *self.until.locked() && (self.host.current)()
    }
    fn valid(&self, d: DeviceId) -> bool {
        self.active() && self.peers.locked().contains(&d) && self.direct(d)
    }
    fn direct(&self, d: DeviceId) -> bool {
        self.bg.upgrade().is_some_and(|b| matches!(b.status().borrow().peers.get(&d), Some(PeerPath::Direct { .. })))
    }
    fn wake(&self) {
        if let Some(t) = self.thread.locked().as_ref() {
            t.unpark();
        }
    }
}
