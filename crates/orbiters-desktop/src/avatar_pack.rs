//! Which avatars of this computer's Unity projects its person's other computers may show, packed for them: what the device link asks
//! ([`Shelf`]), and the process that reads one from its project and packs it (`--pack-avatar`; a project's takes hundreds of
//! megabytes, which the service would keep). One at a time, and none while a game runs. `docs/avatar-link-design.md`.
use crate::children::{self, Tie};
use orbiters_avatar_link::{Found, Shelf};
use orbiters_core::locks::*;
use orbiters_projects::character::{self, packed::{self, Folders, State}, Source, Wearing};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const ARGUMENT: &str = "--pack-avatar";
/// Which copy of an avatar the person chose, by avatar (`home_character::copies` writes it, in the window).
pub const CHOSEN: &str = "avatar-copies.json";
/// A project on a slow disk, never opened in Unity here, has every `.meta` file of it read.
const READS_FOR: Duration = Duration::from_secs(600);
/// How soon a game that starts, and the end of the process, are seen.
const LOOK: Duration = Duration::from_millis(100);
/// Avatars waiting, and those that could not be packed: more is somebody asking for the sake of it.
const MOST: usize = 16;

/// What the process is told on its input.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Job {
    avatar: String,
    source: Source,
    /// As it is worn in the game here.
    wearing: Wearing,
    chosen: bool,
    folder: PathBuf,
}

/// `orbiters-desktop --pack-avatar`: one avatar, then gone.
pub fn run() -> anyhow::Result<()> {
    orbiters_projects::discovery::low_priority();
    let job: Job = serde_json::from_reader(std::io::stdin().lock())?;
    let began = std::time::Instant::now();
    let limits = character::Limits::new(READS_FOR);
    let list = packed::make(&Folders::at(job.folder), &job.avatar, &job.source, &job.wearing, job.chosen, &limits)?;
    let (kb, ms) = (list.total() / 1000, began.elapsed().as_millis());
    orbiters_core::log_info!("avatar for the other computers: read and packed in {ms} ms, {kb} KB", ms = ms, kb = kb); // i18n: not shown (the log)
    Ok(())
}

/// The process while it runs, or a test's.
trait Running: Send {
    fn ended(&mut self) -> Option<bool>;
    fn kill(&mut self);
}

impl Running for Child {
    fn ended(&mut self) -> Option<bool> {
        self.try_wait().map(|s| s.as_ref().map(ExitStatus::success)).unwrap_or(Some(false))
    }
    fn kill(&mut self) {
        let _ = Child::kill(self);
        let _ = self.wait();
    }
}

fn start(job: &Job) -> std::io::Result<Box<dyn Running>> {
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.arg(ARGUMENT).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
    // What is kept of a project's reading is looked at here too.
    cmd.env("ORBITERS_PREVIEW_CACHE", orbiters_projects::scene::cache_root());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW and BELOW_NORMAL_PRIORITY_CLASS: it gives way to everything.
        cmd.creation_flags(0x0800_0000 | 0x0000_4000);
    }
    let mut child = children::start(&mut cmd, "avatar for the other computers", Tie::Job)?; // i18n: not shown (a process's role, in the log)
    let told = child.stdin.take().map(|mut input| std::io::Write::write_all(&mut input, &serde_json::to_vec(job).unwrap_or_default()));
    if !matches!(told, Some(Ok(()))) {
        Running::kill(&mut child);
        return Err(std::io::Error::other("the process could not be told what to pack")); // i18n: not shown (the log)
    }
    Ok(Box::new(child))
}

#[derive(Default)]
struct Work {
    /// Somebody works on what waits.
    on: bool,
    now: Option<String>,
    waits: VecDeque<String>,
    /// As these were, they could not be packed.
    failed: BTreeMap<String, State>,
}

/// The packed avatars of this computer's projects.
#[derive(Clone)]
pub struct Packs(Arc<Inner>);

struct Inner {
    folders: Folders,
    /// Where the copies chosen by hand are kept.
    home: PathBuf,
    playing: Box<dyn Fn() -> bool + Send + Sync>,
    /// Which VRChat account wears them, once that is known.
    wearer: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    projects: fn() -> Vec<orbiters_projects::discovery::Project>,
    start: Box<dyn Fn(&Job) -> std::io::Result<Box<dyn Running>> + Send + Sync>,
    work: Mutex<Work>,
}

impl Packs {
    /// `playing`: a game runs here.
    pub fn new(playing: impl Fn() -> bool + Send + Sync + 'static, wearer: Arc<dyn Fn() -> Option<String> + Send + Sync>) -> Self {
        Self(Arc::new(Inner {
            folders: Folders::default(),
            home: orbiters_core::paths::home_dir(),
            playing: Box::new(playing),
            wearer,
            projects: || orbiters_projects::discovery::cached().projects.to_vec(),
            start: Box::new(start),
            work: Mutex::default(),
        }))
    }
}

impl Inner {
    /// The copy chosen by hand. (The window writes it: read each time.)
    fn chosen(&self, avatar: &str) -> Option<Source> {
        let all: BTreeMap<String, Source> = serde_json::from_slice(&std::fs::read(self.home.join(CHOSEN)).ok()?).ok()?;
        all.get(avatar).cloned()
    }

    /// Where the avatar is read from, and whether the hand chose it.
    fn source(&self, avatar: &str) -> Option<(Source, bool)> {
        let chosen = self.chosen(avatar).filter(|s| s.scene_or_prefab.is_file()).map(|s| (s, true));
        chosen.or_else(|| character::find(avatar, &(self.projects)()).map(|s| (s, false)))
    }

    /// (What was switched on or off on this computer's Home alone is not theirs.)
    fn wearing(&self, avatar: &str) -> Wearing {
        Wearing::new(avatar, (self.wearer)(), Default::default())
    }

    fn work(&self) {
        loop {
            let avatar = {
                let mut work = self.work.locked();
                work.now = work.waits.pop_front();
                work.on = work.now.is_some();
                let Some(avatar) = work.now.clone() else { return };
                avatar
            };
            let Some((source, chosen)) = self.source(&avatar) else { continue };
            let wearing = self.wearing(&avatar);
            let before = State::of(&source, &wearing);
            let job = Job { avatar: avatar.clone(), source, wearing, chosen, folder: self.folders.root().into() };
            let good = match (self.start)(&job) {
                Ok(mut child) => loop {
                    if let Some(good) = child.ended() {
                        break good;
                    }
                    if (self.playing)() {
                        // Who still wants it asks again after the game.
                        child.kill();
                        let mut work = self.work.locked();
                        work.waits.clear();
                        (work.now, work.on) = (None, false);
                        return;
                    }
                    std::thread::sleep(LOOK);
                },
                Err(e) => {
                    orbiters_core::log_warn!("avatar for the other computers: its process could not start: {e}", e = e); // i18n: not shown (the log)
                    false
                }
            };
            let after = State::of(&job.source, &job.wearing);
            if !good && after.scene == before.scene && !children::quitting() {
                orbiters_core::log_info!("avatar for the other computers: it could not be read or packed; not tried again as it is"); // i18n: not shown (the log)
                let mut work = self.work.locked();
                if work.failed.len() >= MOST {
                    work.failed.pop_first();
                }
                work.failed.insert(avatar, after);
            }
        }
    }
}

impl Shelf for Packs {
    fn find(&self, avatar: &str, quiet: bool) -> Option<Found> {
        let kept = packed::kept(&self.0.folders, avatar);
        if quiet {
            return match kept {
                Some((path, note)) => Some(Found { chosen: note.chosen, saved: note.saved(), packed: Some(path), current: false }),
                // It is in a project here, by the lists of this app alone.
                None => (self.0.chosen(avatar).is_some() || (self.0.projects)().iter().any(|p| p.avatars.iter().any(|a| a.id == avatar))).then(Found::default),
            };
        }
        let (source, chosen) = self.0.source(avatar)?;
        let state = State::of(&source, &self.0.wearing(avatar));
        let current = kept.as_ref().is_some_and(|(_, note)| note.is_of(&state));
        let packed = kept.map(|k| k.0);
        packed.iter().for_each(|p| packed::used(p));
        Some(Found { chosen, saved: state.saved(), packed, current })
    }

    fn make(&self, avatar: &str) -> bool {
        let Some((source, _)) = self.0.source(avatar) else { return false };
        let state = State::of(&source, &self.0.wearing(avatar));
        let mut work = self.0.work.locked();
        if work.failed.get(avatar) == Some(&state) {
            return false;
        }
        if work.now.as_deref() == Some(avatar) || work.waits.iter().any(|a| a == avatar) {
            return true;
        }
        if work.waits.len() >= MOST {
            return false;
        }
        work.waits.push_back(avatar.into());
        if !work.on {
            let inner = self.0.clone();
            work.on = orbiters_core::threads::start("avatar-pack", move || inner.work());
        }
        work.on
    }

    fn kept(&self, avatar: &str) -> Option<PathBuf> {
        packed::file(&self.0.folders.elsewhere(), avatar).filter(|p| p.is_file())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_projects::discovery::Project;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
    use std::time::Instant;

    const AVATAR: &str = "avtr_00000000-0000-4000-8000-000000000007";
    static STARTED: AtomicUsize = AtomicUsize::new(0);

    /// A process that goes on until it is told how it ends.
    struct Made(Arc<Mutex<Option<bool>>>, Arc<AtomicBool>);
    impl Running for Made {
        fn ended(&mut self) -> Option<bool> {
            *self.0.locked()
        }
        fn kill(&mut self) {
            self.1.store(true, SeqCst);
        }
    }

    fn wait(what: &str, f: impl Fn() -> bool) {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn it_is_packed_once_from_the_copy_chosen_and_never_beside_a_game() {
        let dir = std::env::temp_dir().join(format!("orbiters-packs-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("home")).unwrap();
        let scene = |name: &str| {
            let path = dir.join(name);
            std::fs::write(&path, "%YAML").unwrap();
            Source { project: dir.clone(), scene_or_prefab: path, object: "Fox".into(), avatar_id: String::new() }
        };
        let (hand, end, killed, game) = (scene("Hand.unity"), Arc::new(Mutex::new(None)), Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        std::fs::write(dir.join("home").join(CHOSEN), serde_json::to_vec(&BTreeMap::from([(AVATAR, &hand)])).unwrap()).unwrap();
        let (e, k, g, h) = (end.clone(), killed.clone(), game.clone(), hand.clone());
        let packs = Packs(Arc::new(Inner {
            folders: Folders::at(dir.join("kept")),
            home: dir.join("home"),
            playing: Box::new(move || g.load(SeqCst)),
            wearer: Arc::new(|| None),
            projects: Vec::<Project>::new,
            start: Box::new(move |job| {
                assert!(job.source == h && job.chosen && job.avatar == AVATAR);
                STARTED.fetch_add(1, SeqCst);
                Ok(Box::new(Made(e.clone(), k.clone())))
            }),
            work: Mutex::default(),
        }));
        let idle = || !packs.0.work.locked().on;

        assert!(packs.find("avtr_00000000-0000-4000-8000-000000000008", false).is_none() && !packs.make("avtr_00000000-0000-4000-8000-000000000008"));
        let found = packs.find(AVATAR, false).unwrap();
        assert!(found.chosen && found.packed.is_none() && !found.current);
        assert!(packs.find(AVATAR, true).is_some(), "known in a game, that it is here");
        assert!(packs.make(AVATAR) && packs.make(AVATAR));
        wait("it starts", || STARTED.load(SeqCst) == 1);
        assert!(packs.make(AVATAR));

        // A game: the process goes, and that was no fault of the avatar's.
        game.store(true, SeqCst);
        wait("it stops", idle);
        assert!(killed.load(SeqCst));
        game.store(false, SeqCst);
        assert!(packs.make(AVATAR));
        wait("it starts again", || STARTED.load(SeqCst) == 2);

        // It cannot be read: not again, until something of it is saved.
        *end.locked() = Some(false);
        wait("it is over", idle);
        assert!(!packs.make(AVATAR));
        assert_eq!(STARTED.load(SeqCst), 2);
        std::fs::write(&hand.scene_or_prefab, "%YAML, and more").unwrap();
        *end.locked() = Some(true);
        assert!(packs.make(AVATAR));
        wait("it is over", idle);
        assert_eq!(STARTED.load(SeqCst), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
