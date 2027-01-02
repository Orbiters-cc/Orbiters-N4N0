//! The avatar worn, when only another computer of the person's has its project: its parts as the link brought them (first those it can be
//! drawn with, then all), or the file kept of it. Read, checked and kept here, on Home's worker: the service that brings them never
//! unpacks. `docs/avatar-link-design.md`.

use crate::state::Snapshot;
use orbiters_avatar_link::{self as link, Command, Stage, Version, Why};
use orbiters_character::format::Character;
use orbiters_character::packed::{self, List};
use orbiters_projects::character::packed::{file, used, Folders};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Unpacking one gives up after this.
const OPENS_FOR: Duration = Duration::from_secs(5);
/// That it is wanted is said again this often ([`link::WANTED_FOR`]).
const AGAIN_AFTER: Duration = Duration::from_secs(20);
/// Nothing is said of one that is there before this.
const QUIET_FOR: Duration = Duration::from_secs(1);
/// Whether any computer has it is known by then, or it is taken for no.
const ANSWERS_IN: Duration = Duration::from_secs(3);

/// What there is to say of it while it does not stand there; each names the computer ([`computer`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Coming,
    /// A game runs there, and nothing of it is packed.
    Playing,
    UpdateThere,
    UpdateHere,
    Unreadable,
    /// It could not be brought: it can be asked for again.
    Not,
}

/// The parts of it that came.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Parts {
    version: Version,
    /// All of them; else those it can be drawn with.
    all: bool,
    folder: PathBuf,
    device: String,
}

/// Which one is shown: its version, and whether every picture of it is sharp.
pub(super) type Came = (Version, bool);

/// Avatars of the person's other computers may be shown.
fn on(snap: &Snapshot) -> bool {
    snap.settings.devices.sync && snap.settings.devices.share_projects
}

/// What the link says of this avatar.
fn told<'a>(snap: &'a Snapshot, avatar: &str) -> Option<&'a link::Snapshot> {
    snap.devices.avatar.as_ref().filter(|a| on(snap) && a.avatar == avatar)
}

/// What there is of it to look at, beside the file kept; none: nothing from elsewhere is shown.
pub(super) fn heard(snap: &Snapshot, avatar: &str) -> Option<Option<Parts>> {
    on(snap).then(|| {
        let a = told(snap, avatar)?;
        let all = a.stage == Stage::All;
        (all || a.stage == Stage::Small).then_some(())?;
        Some(Parts { version: a.version?, all, folder: a.folder.clone()?, device: a.device.clone()? })
    })
}

/// The name of the computer it comes from.
pub fn computer(snap: &Snapshot) -> Option<&str> {
    let id = snap.devices.avatar.as_ref()?.device.as_deref()?;
    snap.devices.devices.iter().find(|d| d.id == id).map(|d| d.name.trim()).filter(|n| !n.is_empty())
}

pub(super) enum Look {
    /// Nothing of it is here.
    Nothing,
    /// As it was, or better than what came.
    Same,
    Ready(Box<Character>, Came),
}

/// Why one was not opened.
enum No {
    /// It is not there (any more), or the worker was told to stop.
    Gone,
    Bad(anyhow::Error),
}

/// The best there is of it. `shown`: the one that stands there now. The second is what the link is to be told.
pub(super) fn look(folders: &Folders, avatar: &str, parts: Option<&Parts>, shown: Option<Came>, cancel: &AtomicBool) -> (Look, Option<Command>) {
    let mut says = None;
    // (One that stands there sharp waits for all of the next.)
    if let Some(p) = parts.filter(|p| shown.is_none_or(|(version, whole)| if version == p.version { p.all && !whole } else { p.all || !whole })) {
        match opened(p, avatar, cancel) {
            Ok((c, list)) => {
                if p.all {
                    let whole = (0..list.sections.len()).map(|i| section(p, &list, i)).collect::<Option<Vec<_>>>();
                    match whole.map(|w| list.file(&w).and_then(|bytes| folders.keep(avatar, &p.device, &bytes))) {
                        Some(Ok(())) => says = Some(Command::Checked { version: p.version, good: true }),
                        Some(Err(e)) => log_info!("home character: the avatar that came is not kept: {why}", why = format!("{e:#}")), // i18n: not shown (the log)
                        None => {}
                    }
                }
                return (Look::Ready(Box::new(c), (p.version, p.all)), says);
            }
            Err(No::Bad(e)) => {
                log_info!("home character: the avatar that came cannot be shown: {why}", why = format!("{e:#}")); // i18n: not shown (the log)
                says = Some(Command::Checked { version: p.version, good: false });
            }
            Err(No::Gone) => {}
        }
    }
    let look = match kept(folders, avatar, shown, cancel) {
        Ok(look) => look,
        Err(No::Bad(e)) => {
            log_info!("home character: the avatar kept is not one, and goes: {why}", why = format!("{e:#}")); // i18n: not shown (the log)
            folders.forget(avatar);
            Look::Nothing
        }
        Err(No::Gone) => Look::Nothing,
    };
    // What stands there stays, whatever became of its file.
    (if matches!(look, Look::Nothing) && shown.is_some() { Look::Same } else { look }, says)
}

/// A section that is here and what the list says.
fn section(p: &Parts, list: &List, i: usize) -> Option<Vec<u8>> {
    let s = list.sections.get(i)?;
    let path = link::part_file(&p.folder, &s.hash);
    (path.metadata().ok()?.len() == u64::from(s.len)).then_some(())?;
    std::fs::read(path).ok().filter(|b| s.holds(b))
}

fn opened(p: &Parts, avatar: &str, cancel: &AtomicBool) -> Result<(Character, List), No> {
    let mut bytes = vec![];
    File::open(link::list_file(&p.folder, &p.version)).and_then(|f| f.take(packed::limits::LIST_BYTES as u64 + 1).read_to_end(&mut bytes)).map_err(|_| No::Gone)?;
    let list = List::read(&bytes).map_err(No::Bad)?;
    let c = open(&list, avatar, &|i| section(p, &list, i), cancel)?;
    Ok((c, list))
}

fn kept(folders: &Folders, avatar: &str, shown: Option<Came>, cancel: &AtomicBool) -> Result<Look, No> {
    let path = file(&folders.elsewhere(), avatar).ok_or(No::Gone)?;
    let mut f = File::open(&path).map_err(|_| No::Gone)?;
    used(&path);
    let list = List::of_file(&mut f).map_err(No::Bad)?;
    let came = (list.version(), true);
    if shown == Some(came) {
        return Ok(Look::Same);
    }
    let f = Mutex::new(f);
    let began = Instant::now();
    // (One this computer had no time for is a good one all the same.)
    let c = open(&list, avatar, &|i| part_of(&f, &list, i), cancel).map_err(|e| if began.elapsed() > OPENS_FOR { No::Gone } else { e })?;
    Ok(Look::Ready(Box::new(c), came))
}

fn part_of(f: &Mutex<File>, list: &List, i: usize) -> Option<Vec<u8>> {
    use orbiters_core::locks::*;
    let mut bytes = vec![0; list.sections.get(i)?.len as usize];
    let mut f = f.locked();
    f.seek(SeekFrom::Start(list.at(i)?)).ok()?;
    f.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

fn open(list: &List, avatar: &str, section: &(dyn Fn(usize) -> Option<Vec<u8>> + Sync), cancel: &AtomicBool) -> Result<Character, No> {
    if list.avatar != avatar {
        return Err(No::Bad(anyhow::anyhow!("another avatar's"))); // i18n: not shown (the log)
    }
    let began = Instant::now();
    let stop = || cancel.load(Ordering::Relaxed) || began.elapsed() > OPENS_FOR;
    packed::open(list, section, &stop).map_err(|e| if cancel.load(Ordering::Relaxed) { No::Gone } else { No::Bad(e) })
}

/// What Home asks of the link, and what it says of the answer.
#[derive(Default)]
pub(super) struct Asks {
    /// What was said last: of which run of the link, and when.
    said: Option<(u64, String, Instant)>,
    queue: Vec<Command>,
    line: Option<Line>,
    /// Nothing is known yet: neither that a computer has it nor that none has.
    open: bool,
}

impl Asks {
    pub fn say(&mut self, command: Command) {
        self.queue.push(command);
    }
    pub fn take(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.queue)
    }
    /// What there is to say of it instead of "no project here has it": a line, or nothing yet.
    pub fn line(&self) -> Option<Option<Line>> {
        self.line.map(Some).or_else(|| self.open.then_some(None))
    }

    /// It is not known yet whether another computer has it, or it may be here in a moment: nothing is said of it.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// No avatar of another computer is wanted (any more): a game runs, one of this computer's stands there, or none does.
    pub fn none(&mut self) {
        (self.line, self.open) = (None, false);
        if self.said.take().is_some() {
            self.queue.push(Command::Want(None));
        }
    }

    /// Once a frame while no project here has the avatar worn, `since` then.
    pub fn turn(&mut self, ctx: &egui::Context, snap: &Snapshot, avatar: &str, since: Instant) {
        if !on(snap) || snap.devices.devices.is_empty() {
            return self.none();
        }
        let generation = snap.devices.generation;
        let left = self.said.as_ref().filter(|s| s.0 == generation && s.1 == avatar).map(|s| AGAIN_AFTER.saturating_sub(s.2.elapsed()));
        if left.is_none_or(|l| l.is_zero()) {
            self.said = Some((generation, avatar.into(), Instant::now()));
            self.queue.push(Command::Want(Some(avatar.into())));
        }
        ctx.request_repaint_after(left.filter(|l| !l.is_zero()).unwrap_or(AGAIN_AFTER));
        let line = told(snap, avatar).filter(|_| computer(snap).is_some()).and_then(line);
        let waited = since.elapsed();
        let nobody = told(snap, avatar).is_some_and(|a| matches!(a.stage, Stage::Nowhere | Stage::Kept));
        let quiet = match line {
            Some(Line::Coming) => QUIET_FOR,
            None if !nobody => ANSWERS_IN,
            _ => Duration::ZERO,
        };
        self.open = waited < quiet;
        self.line = line.filter(|_| !self.open);
        if self.open {
            ctx.request_repaint_after(quiet - waited);
        }
    }
}

fn line(a: &link::Snapshot) -> Option<Line> {
    match a.stage {
        // (Asked for, and no computer has answered.)
        Stage::Looking => a.device.is_some().then_some(Line::Coming),
        Stage::Coming | Stage::Small | Stage::All => Some(Line::Coming),
        Stage::Nowhere | Stage::Kept => None,
        Stage::Not => Some(match a.why {
            Some(Why::Making) => Line::Coming,
            Some(Why::Playing) => Line::Playing,
            Some(Why::UpdateThere) => Line::UpdateThere,
            Some(Why::UpdateHere) => Line::UpdateHere,
            Some(Why::Unreadable) => Line::Unreadable,
            Some(Why::Broken | Why::Stopped | Why::NoSpace | Why::Disk) | None => Line::Not,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{own, Copies, Host, Kept, Reader, Said};
    use super::*;
    use crate::parts::public_avatars::Wears;
    use orbiters_character::made_up::{character, Build};
    use orbiters_projects::character::Source;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;

    const AVATAR: &str = "avtr_00000000-0000-4000-8000-000000000007";

    fn packed() -> (List, Vec<Vec<u8>>) {
        let mut c = character(Build::HUMAN);
        c.avatar_id = AVATAR.into();
        // (Large enough to have a sharp picture beside its small one.)
        let mut data = std::io::Cursor::new(vec![]);
        image::RgbaImage::from_fn(512, 512, |x, y| image::Rgba([(x * 7 % 251) as u8, (y * 5 % 241) as u8, 90, 255])).write_to(&mut data, image::ImageFormat::Png).unwrap();
        c.pictures[0] = orbiters_character::format::Picture { width: 512, height: 512, linear: c.pictures[0].linear, data: data.into_inner() };
        packed::pack(&c, &|| false).unwrap()
    }

    /// The other computer's part of it, and this one's Home.
    struct Two {
        dir: PathBuf,
        host: Host,
        snap: Snapshot,
        list: List,
        parts: Vec<Vec<u8>>,
        /// A project of this computer has it.
        here: Arc<AtomicBool>,
        loads: Arc<AtomicUsize>,
        opened_with: usize,
    }

    impl Two {
        fn new(name: &str) -> Self {
            let dir = own::tests::folder(name);
            let (list, parts) = packed();
            assert!(list.sections.len() > 2);
            let mut snap = Snapshot::new(Default::default());
            snap.public_avatars.wears = Some(Wears { user: None, avatar: AVATAR.into() });
            (snap.settings.devices.sync, snap.settings.devices.share_projects, snap.devices.generation) = (true, true, 3);
            snap.devices.devices = vec![serde_json::from_value(serde_json::json!({ "id": "other", "name": "Desk", "platform": "windows" })).unwrap()];
            let (here, loads) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)));
            let mut two = Self { host: Host::default(), dir, snap, list, parts, here, loads, opened_with: 0 };
            two.host = two.home();
            two
        }

        fn home(&self) -> Host {
            let (here, loads) = (self.here.clone(), self.loads.clone());
            let reader = Reader {
                projects: self.dir.join("projects.json"),
                own: self.dir.clone(),
                folders: Folders::at(self.dir.join("link")),
                copies: Arc::new(Copies::new(self.dir.clone())),
                choices: Arc::new(Kept::new(self.dir.clone(), "avatar-parts.json")),
                game: None,
                shapes: Arc::new(|_, _, _| anyhow::bail!("none of it")),
                menu: Arc::new(|_, _, _| anyhow::bail!("none of it")),
                find: Arc::new(move |a| here.load(Ordering::Relaxed).then(|| Source { project: "p".into(), scene_or_prefab: "s".into(), object: "Fox".into(), avatar_id: a.into() })),
                files: Arc::new(|_, _| Some(1)),
                load: Arc::new(move |_, _, _, _| {
                    loads.fetch_add(1, Ordering::Relaxed);
                    Ok(orbiters_projects::character::Loaded { character: Arc::default(), parts: vec![], files: Some(1), keep: None })
                }),
            };
            Host { reader: Some(reader), ..Host::default() }
        }

        /// The first `n` parts are here, and the link says `stage`.
        fn came(&mut self, n: usize, stage: Stage) {
            let (folder, version) = (self.dir.join("coming"), self.list.version());
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(link::list_file(&folder, &version), self.list.bytes().unwrap()).unwrap();
            for (s, b) in self.list.sections.iter().zip(&self.parts).take(n) {
                std::fs::write(link::part_file(&folder, &s.hash), b).unwrap();
            }
            self.says(stage, None);
            self.snap.devices.avatar.as_mut().unwrap().version = Some(version);
            self.snap.devices.avatar.as_mut().unwrap().folder = Some(folder);
        }
        fn says(&mut self, stage: Stage, why: Option<Why>) {
            self.snap.devices.avatar = Some(link::Snapshot { avatar: AVATAR.into(), device: Some("other".into()), stage, why, version: None, folder: None, done: 0, total: 0 });
        }

        fn frame(&mut self) {
            let opened = &mut self.opened_with;
            self.host.follow(&egui::Context::default(), &self.snap, |_| *opened += 1);
        }
        fn until(&mut self, what: impl Fn(&Host) -> bool) -> bool {
            own::tests::until(|| {
                self.frame();
                what(&self.host)
            })
        }
        fn shown(&self) -> Option<Came> {
            self.host.from.as_ref().and_then(|f| f.came).filter(|_| self.host.has.is_some())
        }
        fn kept(&self) -> bool {
            file(&Folders::at(self.dir.join("link")).elsewhere(), AVATAR).unwrap().is_file()
        }
        /// Looked at once more, and nothing else happens by itself.
        fn settle(&mut self) {
            self.host.looked = None;
            assert!(self.until(|h| h.working.is_none() && h.from.is_some()));
        }
    }

    impl Drop for Two {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// It is asked for, stands there with what came first, and gets sharp without its animation beginning again; kept then, it is there
    /// with the other computer away. A project of this computer that has it goes before it.
    #[test]
    fn it_comes_soft_then_sharp_and_stays() {
        let mut t = Two::new("elsewhere-comes");
        assert!(t.until(|h| h.from.is_some()));
        assert_eq!(t.host.asks(), [Command::Want(Some(AVATAR.into()))]);
        t.frame();
        assert!(t.host.asks().is_empty(), "once, not with every frame");
        let version = t.list.version();
        t.came(2, Stage::Small);
        assert!(t.until(|h| h.has.is_some()));
        assert_eq!(t.shown(), Some((version, false)));
        assert!(!t.kept() && t.host.asks().is_empty());

        t.host.play("nose-boop");
        t.opened_with = 0;
        t.came(usize::MAX, Stage::All);
        assert!(t.until(|h| h.from.as_ref().unwrap().came == Some((version, true))));
        assert_eq!(t.opened_with, 0, "it goes on as it was");
        assert_eq!(t.host.asks(), [Command::Checked { version, good: true }]);
        assert!(t.kept());

        // Another day, the other computer off.
        std::fs::remove_dir_all(t.dir.join("coming")).unwrap();
        t.snap.devices.avatar = None;
        t.host = t.home();
        assert!(t.until(|h| h.has.is_some()));
        assert_eq!(t.shown(), Some((version, true)));
        // Its file cleaned up while it stands there: it stays.
        std::fs::remove_dir_all(t.dir.join("link")).unwrap();
        t.settle();
        assert!(t.host.has.is_some());

        t.host.asks();
        t.here.store(true, Ordering::Relaxed);
        std::fs::write(t.dir.join("projects.json"), "[]").unwrap();
        t.settle();
        t.frame();
        assert_eq!((t.shown(), t.loads.load(Ordering::Relaxed)), (None, 1));
        assert_eq!(t.host.asks(), [Command::Want(None)]);
    }

    /// Another is put on that no project here has: the one before it stands on while it is not known whether another computer has it, so
    /// that Home's columns do not go out and back; then it goes. A game that starts meanwhile takes no picture of it for the new one.
    #[test]
    fn the_one_before_it_stands_until_there_is_something_to_say() {
        const BEFORE: &str = "avtr_00000000-0000-4000-8000-000000000008";
        let stood = |name: &str| {
            let mut t = Two::new(name);
            t.snap.public_avatars.wears = Some(Wears { user: None, avatar: BEFORE.into() });
            t.here.store(true, Ordering::Relaxed);
            assert!(t.until(|h| h.has.as_deref() == Some(BEFORE)));
            t.here.store(false, Ordering::Relaxed);
            t.snap.public_avatars.wears = Some(Wears { user: None, avatar: AVATAR.into() });
            t
        };
        let mut t = stood("elsewhere-before");
        assert!(t.until(|h| h.from.is_some()));
        assert!(t.host.asks.is_open() && t.host.has.as_deref() == Some(BEFORE), "nothing is known yet");
        t.says(Stage::Coming, None);
        t.frame();
        assert!(t.host.has.is_some(), "it may be here in a moment");
        t.host.worn = Instant::now().checked_sub(QUIET_FOR);
        t.frame();
        assert!(t.host.has.is_none());
        assert_eq!(t.host.asks.line(), Some(Some(Line::Coming)));

        // Known at once that none has it.
        let mut t = stood("elsewhere-before-none");
        t.says(Stage::Nowhere, None);
        assert!(t.until(|h| h.from.is_some()));
        assert!(t.host.has.is_none() && t.host.asks.line().is_none());

        let mut t = stood("elsewhere-before-game");
        assert!(t.until(|h| h.from.is_some()));
        assert!(t.host.has.is_some());
        t.host.stage_game(true);
        t.frame();
        assert!(t.host.has.is_none());
    }

    /// What came and is no avatar is not kept and not shown, the link is told, and what stood there stays; a kept file that is none goes.
    #[test]
    fn a_broken_one_is_not_kept_and_takes_nothing_away() {
        let mut t = Two::new("elsewhere-broken");
        let good = (t.list.clone(), t.parts.clone());
        let broken = {
            // (What the list says of it is true: only what is in it is not a model.)
            let mut parts = t.parts.clone();
            let at = parts[0].len() / 2;
            parts[0][at..].fill(0xa5);
            let mut list = t.list.clone();
            list.sections[0] = packed::Section::of(list.sections[0].part, &parts[0]);
            (list, parts)
        };
        (t.list, t.parts) = broken.clone();
        t.came(usize::MAX, Stage::All);
        let bad = Command::Checked { version: t.list.version(), good: false };
        assert!(own::tests::until(|| {
            t.frame();
            t.host.asks().contains(&bad)
        }));
        assert!(t.host.has.is_none() && !t.kept());

        (t.list, t.parts) = good;
        t.came(usize::MAX, Stage::All);
        assert!(t.until(|h| h.has.is_some()) && t.kept());
        let stands = t.shown();
        t.host.asks();
        (t.list, t.parts) = broken.clone();
        t.came(usize::MAX, Stage::All);
        assert!(own::tests::until(|| {
            t.frame();
            t.host.asks().contains(&bad)
        }));
        assert!(stands.is_some() && t.shown() == stands && t.kept());

        // Kept, and damaged since.
        let path = file(&Folders::at(t.dir.join("link")).elsewhere(), AVATAR).unwrap();
        std::fs::write(&path, broken.0.file(&broken.1).unwrap()).unwrap();
        t.snap.devices.avatar = None;
        t.host = t.home();
        assert!(t.until(|h| h.from.is_some()));
        assert!(t.host.has.is_none() && !path.exists());
    }

    /// The app learnt another form since it was kept, and the computer that has its project is off: it stands there as it did, and stays.
    #[test]
    fn a_copy_kept_by_the_app_before_this_one_is_still_shown() {
        let mut t = Two::new("elsewhere-older");
        let folders = Folders::at(t.dir.join("link"));
        folders.keep(AVATAR, "other", &t.list.file(&t.parts).unwrap()).unwrap();
        let path = file(&folders.elsewhere(), AVATAR).unwrap();
        let mut bytes = std::fs::read(&path).unwrap();
        // (Its number stands after the eight letters it begins with.)
        bytes[8..12].copy_from_slice(&2u32.to_le_bytes());
        std::fs::write(&path, bytes).unwrap();
        assert!(t.until(|h| h.from.is_some()));
        assert!(t.host.has.is_some() && path.exists());
    }

    /// Nothing is asked with sharing off, in a game or with no other computer, and what came goes when sharing does.
    #[test]
    fn nothing_is_asked_that_should_not_be() {
        let mut t = Two::new("elsewhere-asks");
        t.snap.vrchat.running = true;
        t.frame();
        assert!(t.host.asks().is_empty());
        t.snap.vrchat.running = false;
        t.came(usize::MAX, Stage::All);
        assert!(t.until(|h| h.has.is_some()));
        t.host.asks();
        t.snap.vrchat.running = true;
        t.frame();
        assert_eq!(t.host.asks(), [Command::Want(None)]);
        t.snap.vrchat.running = false;
        // (It let go of everything for the game: read once more.)
        assert!(t.until(|h| h.from.is_some() && h.working.is_none() && h.has.is_some()));
        t.frame();
        assert_eq!(t.host.asks().first(), Some(&Command::Want(Some(AVATAR.into()))));
        // (Another run of the link knows of nothing.)
        t.snap.devices.generation += 1;
        t.frame();
        assert_eq!(t.host.asks(), [Command::Want(Some(AVATAR.into()))]);
        t.snap.settings.devices.share_projects = false;
        assert!(t.until(|h| h.has.is_none()));
        assert_eq!(t.host.asks(), [Command::Want(None)]);
        t.settle();
        assert_eq!((t.host.asks(), t.host.said()), (vec![], Said::Nowhere));
        t.snap.settings.devices.share_projects = true;
        t.snap.devices.devices.clear();
        t.snap.devices.avatar = None;
        t.settle();
        assert!(t.host.asks().is_empty());
    }

    /// What is said while it does not come, and when: a quick answer is waited for, and a computer without a name is not spoken of.
    #[test]
    fn what_is_said_of_it() {
        let mut t = Two::new("elsewhere-says");
        assert!(t.until(|h| h.from.is_some()));
        t.frame();
        assert_eq!(t.host.said(), Said::Nothing, "it is being asked for");
        let says = |t: &mut Two, stage, why, waited: u64| {
            t.says(stage, why);
            t.host.worn = Instant::now().checked_sub(Duration::from_millis(waited));
            t.frame();
            t.host.said()
        };
        assert_eq!(says(&mut t, Stage::Nowhere, None, 100), Said::Nowhere);
        assert_eq!(says(&mut t, Stage::Coming, None, 100), Said::Nothing);
        assert_eq!(says(&mut t, Stage::Coming, None, 1_100), Said::Elsewhere(Line::Coming));
        assert_eq!(says(&mut t, Stage::Looking, Some(Why::Making), 1_100), Said::Elsewhere(Line::Coming));
        assert_eq!(says(&mut t, Stage::Not, Some(Why::Playing), 100), Said::Elsewhere(Line::Playing));
        assert_eq!(says(&mut t, Stage::Not, Some(Why::Stopped), 100), Said::Elsewhere(Line::Not));
        t.snap.devices.devices[0].name = " ".into();
        assert_eq!(says(&mut t, Stage::Not, Some(Why::Playing), 4_000), Said::Nowhere);
        t.snap.devices.avatar = None;
        t.frame();
        assert_eq!(t.host.said(), Said::Nowhere, "no answer at all");
    }
}
